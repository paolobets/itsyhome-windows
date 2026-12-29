# F6 resto — Scala: piano

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** la Panoramica, la barra, le Impostazioni e il benvenuto reggono 9 carte e 7 o più schede, così Documenti (H5) entra senza toccare il guscio.

**Architecture:** le regole (pagina di una carta, salti da tastiera, prestito, ordine salvato) sono funzioni pure in `moduli/panoramica.rs` e `moduli/registro.rs`; il ponte decide quando applicarle; Slint mostra e basta. Gli id dei bersagli restano assoluti (`2k`, `2k + 1`): gli stessi 8 `Posto` fissi mostrano le carte `pagina × 8 + j`. «Ha una pagina» diventa un dato a sé e non si deduce più da «ha una scheda».

**Tech Stack:** Rust 2021, Slint 1.18.1 (Skia software). Nessuna dipendenza nuova.

**Spec:** `docs/superpowers/specs/2026-12-16-assistente-punti-restanti-design.md` §7 riga 10, «Perché F6 prima di H5», §1 (regole comuni); `docs/superpowers/specs/2026-11-20-assistente-ridisegno-design.md` §5.4, §5.5, §5.7, §5.9, §5.10, §11, §13. Bozze: `.superpowers/ux/studio/bozze/screenshot/tc-griglia-12-p1.png`, `-p2.png`, `tc-pan-12.png`, `tc-barre.png`.

## Stato di partenza (letto sul codice a `4fa09a1`)

Oggi su Windows: 8 moduli (`agenti, focus, musica, casa, pc, collegamenti, agenda, mail`), 6 con pagina, quindi 7 schede con la Panoramica. Altrove: 5 moduli, 6 schede.

**Già fatto, non si rifà:**
- Griglia da 1 a 8 carte, voce sulla prima riga, «Aspetta» (G0.2).
- Orologio con 4 tessere, compatti a 3 posti, «+N», «Tutte le app» nella fascia (G0.3).
- Accendere e spegnere i moduli `spegnibile` (G1).
- Rimandati di F1: `claude` → `agenti` con il suo `fissato` (`registro::con_attivo`, `fissato_in`), che chiude anche `Registro::config()`; una voce illeggibile, o `moduli` di tipo sbagliato, non azzera più la configurazione (`lista_tollerante`, `o_predefinito`, H1 e H3). Il file dei rimandati non ha altro per F6; resta solo la perdita delle voci senza id (D15).

**Manca:** le pagine; ↑/↓ fra le righe; Ctrl+0…6; il tetto di 6 nella barra; il prestito; l'ordine in Impostazioni; il quinto interruttore del benvenuto. I moduli di prova si fermano a 8.

### Dove spec e codice non vanno d'accordo

| # | Contraddizione | Scelta |
|---|---|---|
| 1 | Ridisegno §5.5: in Griglia la barra **perde** «Tutte le app». Restanti §7: «dock oltre 6 schede con «Tutte le app»», senza distinguere | D5 |
| 2 | §5.4 «mai più di 7 posti», ma Panoramica + 6 + «Tutte le app» fa 8 | le bozze contano i 7 senza la Panoramica |
| 3 | §5.4 «oltre 6 **moduli**», ma Musica e Mail non hanno una scheda | si contano i moduli **con pagina**; il totale scritto è di tutti gli accesi |
| 4 | Il codice usa `scheda-di(id) >= 0` per dire «ha una pagina»: un settimo modulo con pagina non si aprirebbe | Task 4 |
| 5 | Compatti «valore ≤ 8», ma «tornerà qui» ha 11 caratteri | vale la frase della spec, con la prova di larghezza (Task 7) |
| 6 | Il prestito vuole il segno nell'etichetta della tessera, dove c'è già la capsula del tono: in 182 px non stanno tutti e due | D11 |
| 7 | §5.7 «Impostazioni › Moduli» è una sezione; il codice ha il gruppo «MODULI» in Isola. La regola delle notifiche di §5.7 è superata da H2 (Avvisi) | D7 |
| 8 | §5.9 dava per fatti Ctrl+0…6 e le frecce della griglia: mai costruiti | Task 2 e 5 |
| 9 | §5.5 «Ordine fermo a pannello aperto (dec. 53)», ma l'ordine si può cambiare dalle Impostazioni col pannello aperto | D9: la regola vale per lo stato dei moduli, non per una scelta dell'utente |
| 10 | `tc-griglia-12-p2` mostra «Tutte le app» nella barra di una griglia, §5.5 la toglie | è la griglia aperta dall'Orologio: D5 |
| 11 | `registro::coperta` e `con_moduli::misura_serve` guardano solo le prime 8 carte | Task 1 e 2 |

## Decisioni del piano (da riportare a Paolo nel test finale)

**Pagine**
- **D1 · Tab resta nella pagina mostrata; le frecce la passano.** → dall'ultima carta va alla prima della pagina dopo, ← al contrario. Con 9 carte, Tab attraverso le pagine allontanerebbe la barra. *Costo se sbagliata: una regola in `ordine_tab`.*
- **D2 · Pagina 1 all'apertura, dalla scheda Panoramica e con Ctrl+0; con Backspace si ritrova la pagina lasciata**, col fuoco dov'era. *Costo: una riga.*
- **D3 · Il trascinamento volta al rilascio, da 60 px in su**: la griglia non segue il dito. Uno scatto di rotellina = una pagina. *Costo: si aggiunge lo spostamento dal vivo.*
- **D4 · Durante il cambio pagina (280 ms) clic, Invio e «tieni premuto» non valgono**: sotto il puntatore la carta sta cambiando. *Costo: un clic velocissimo va ripetuto.*

**Barra**
- **D5 · «Tutte le app» nella barra solo con l'Orologio salvato e oltre 6 moduli con pagina.** In Griglia il settimo non ha una scheda: ci si arriva dalla sua carta, dalla ricerca e dalla pillola, e con la sua pagina aperta nessuna scheda è accesa; nell'Orologio è accesa «Tutte le app». *Costo: è in «Da decidere».*
- **D6 · Ctrl+1…6 segue la posizione nella barra**, quindi l'ordine scelto. Non vale nelle caselle di testo, nel menu, nella ricerca e nel giro (come Ctrl+K). Ctrl+7 non fa niente. *Costo: una condizione.*

**Impostazioni**
- **D7 · L'ordine sta nel gruppo «MODULI» di Impostazioni › Isola**, non in una sezione nuova: tutti i moduli, frecce «Su» e «Giù», Alt+↑/↓; l'interruttore solo per chi si spegne già oggi. Agenti, Casa, PC e Collegamenti restano sempre accesi (spegnere Agenti spegnerebbe i permessi). *Costo: si sposta un gruppo.*
- **D8 · Non si costruiscono**, perché §7 riga 10 chiede solo l'ordine: trascinamento delle righe, interruttore «in Panoramica» (`fissato`), «nella pillola», «Gestisci i moduli» nella griglia. `fissato` resta letto e conservato. *Costo: qualche ora ciascuno; «Gestisci i moduli» oggi vale «⋯» › Impostazioni › Isola.*
- **D9 · Un solo ordine per carte, tessere, barra, ricerca e precedenza nella pillola** (ridisegno §5.1), e si applica subito anche a pannello aperto, come gli interruttori: «ordine fermo a pannello aperto» (dec. 53) vieta gli spostamenti di isola, non quelli chiesti dall'utente. Lo dice la riga sotto l'etichetta. *Costo: un secondo ordine per la pillola.*

**Prestito**
- **D10 · «Calmo» = `Calmo` o `Vuoto`; «sotto guarda» = `priorita() < 4`.** Quindi `Fermo` non cede il posto. Ospite: il più urgente fra Aspetta, Guarda ed Errore, a parità il primo nell'ordine; chi è già ospite resta finché è ≥ 4. Il PC non è mai ospite, perché all'apertura riparte da «—». *Costo: una condizione.*
- **D11 · Nella tessera ospite «in prestito» prende il posto della capsula con la parola**, che accanto non ci sta, e si scrive nel colore del tono; la parola la dice Narrator. `tc-pan-12` ci mette anche gli occhietti: qui no, perché le carte non li hanno (`con-occhi: false`). È anche il pulsante che apre il menu: bersaglio di Tab dopo l'azione. Niente clic destro. *Costo: si aggiunge un gesto.*
- **D12 · Aperta la pagina dell'ospite, il prestito finisce subito** da qualunque strada. **Mail e Musica non hanno pagina:** il clic sulla carta le segna viste e la tessera torna alla prossima apertura, perché scambiarla subito metterebbe un'altra app sotto il puntatore. In tutti e due i casi, e dopo «Rimetti …», lo stesso modulo non torna ospite finché il suo tono non scende. *Costo: un avviso già visto resta nei compatti.*
- **D13 · «Tieni qui» mette l'ospite subito prima di chi ha ceduto**, nell'ordine salvato, e lo fissa. Lo scambio secco sbaglierebbe con un ospite non fissato che sta più in alto. *Costo: cambia anche la barra, vedi D9.*
- **D14 · Chi ha ceduto sta sempre nel primo compatto.** Se nel frattempo ha qualcosa da dire, dice il suo tono invece di «tornerà qui». *Costo: un compatto in meno per gli altri.*

**Configurazione e benvenuto**
- **D15 · Le voci di `moduli` senza id si conservano in coda.** Oggi `con_attivo` le perde. Gli elementi che non sono oggetti restano scartati alla lettura, come da H3. *Costo: nullo.*
- **D16 · Benvenuto: oltre 4 interruttori le righe scendono da 44 a 36 px** e ci stanno tutti e 5. Oltre 5 non serve: i moduli spegnibili previsti sono Focus, Musica, Agenda, Mail e Documenti. *Costo: con un sesto si passa allo scorrimento.*

## Global Constraints

- **Compilare solo da PowerShell**, con `$env:CARGO_BUILD_JOBS='4'; $env:CARGO_TARGET_DIR='C:\Work\Sviluppo\itsyhome-windows\target\agente'`. **Mai `target\release`**: da lì girano l'isola di Paolo e gli hook di Claude. Mai `cargo fmt`. Sorgenti con Edit/Write.
- **Sempre `--workspace`, mai `-p`.** Un test solo: `cargo test --workspace --bin assistente <filtro>` o `--lib <filtro>`.
- **Due test a tempo di `claude-hook`** (`senza_isola_esce_in_silenzio`, `barra_stampa_solo_la_riga`) possono cadere al primo avvio: si rilancia una volta e lo si scrive nel rapporto.
- **Cancello verde** di ogni task: `cargo test --workspace`; `cargo clippy --workspace --all-targets -- -D warnings`; `python -I .superpowers/sdd/2026-12-25-assistente-h2-avvisi-per-tipo/verifica_permessi.py` → 0.
- **Prove veloci, tutte:** prima `cargo test --workspace --locked --no-run`, poi gli eseguibili delle prove in parallelo (al più 3 insieme), e per ultimo, da solo, quello di `claude-hook` (`tests/aiutante`), che misura i tempi. Poi clippy. Nel ciclo rosso/verde si lancia solo il filtro che serve. Il rapporto porta i conteggi di tutti.
- **Permessi M3 invariati:** il fuoco non va mai da solo su «Consenti» (ci si arriva solo con Tab o le frecce), da tastiera concede solo Ctrl+Invio esatto, armamento di 600 ms. I corpi dei test protetti non si toccano.
- **Git:** niente stash, tag, rilasci, merge, push, `add -A`, `commit -a`, `--amend`. `git add` solo dei propri file, per nome. Se nell'albero c'è un file non tuo (oggi una spec non tracciata), non si tocca e non si mette in commit.
- **Niente prove dal vivo in questa fetta:** c'è un test unico finale. Mai input reale, mai processi fermati per nome; input sintetico solo con `PostMessage` alle finestre del proprio PID.
- **A riposo nessun fotogramma e nessun timer nuovo.** L'unica animazione nuova è il cambio pagina. RAM privata a riposo ≤ +0,2 MB, CPU media ≤ 0,05 %. Le proprietà Slint si scrivono solo se cambiano.
- **Configurazione:** quella vecchia si legge, i campi sconosciuti (`extra`) e i moduli sconosciuti si conservano, una letta male non si azzera e non si sovrascrive mai.
- **Accessibilità (§5.9, §13):** i bersagli di fuoco sono posti fissi, mai dentro `if` o `for`; ogni comando ha ruolo e nome; nessun simbolo nei testi (solo SVG o `Path`); Ctrl+Alt e AltGr esclusi.
- **Posizioni:** nessuna carta cambia posto per il suo stato; fa eccezione solo il quarto posto col prestito.
- **YAGNI:** oltre le 8 carte si prova coi moduli finti di `moduli::prove`; nessun modulo finto fuori dai test, niente di Documenti.
- **Windows, Ubuntu e macOS verdi in CI.** I test che contano i moduli veri usano `cfg!(windows)`.
- **Codice non ancora chiamato:** `#[allow(dead_code)] // tolto in F6, Task N`.
- **CHANGELOG** a ogni task. I commit finiscono con la riga di attribuzione indicata nel **proprio** system-reminder.
- **Slint:** ciò che il piano dice sul comportamento di `SwipeGestureHandler`, rotellina e `changed` viene dalla lettura dei sorgenti 1.18.1, non da una prova. Se il test dice altro, vale il test: si cambia tecnica, non il comportamento voluto, e lo si scrive nel rapporto.

## Review Focus

1. **Un modulo si spegne mentre si guarda la pagina 2, e resta una pagina sola:** si torna a pagina 1, il fuoco va alla carta più vicina (`moduli_calati_riportano_la_pagina`, Task 2).
2. **Arriva un permesso mentre si è a pagina 2 con una carta sola:** la voce copre la prima riga, il fuoco va su «Nega», Tab prosegue verso la barra e non si perde (`voce_a_pagina_due`, Task 2).
3. **PagGiù con il fuoco sulla stessa posizione nelle due pagine:** Narrator deve leggere la carta nuova (`pag_giu_rida_il_fuoco`, Task 3).
4. **Il tono di un modulo sale o scende col pannello aperto:** nessuna tessera si scambia (`prestito_fermo_a_pannello_aperto`, Task 7).
5. **Ordine cambiato su un file che contiene moduli di una versione più nuova:** quelli restano al loro posto, coi loro campi (`sposta_conserva_gli_sconosciuti`, Task 6).

## Mappa dei file

Percorsi da `crates/assistente/`.

| File | Task | Che cosa cambia |
|---|---|---|
| `src/moduli/mod.rs` | 1 | `prove(n)` fino a 12 |
| `src/moduli/panoramica.rs` | 1, 4, 7, 8 | pagine, `naviga`, geometria con «Tutte le app», prestito, id 370 |
| `src/moduli/registro.rs` | 1, 6, 7, 8 | `coperta`, `sposta`, `con_ospite`, stato del prestito |
| `src/moduli/modulo.rs` | 6 | righe dell'ordine, descrizioni |
| `src/pannello.rs` | 1, 2, 4, 7, 8 | `composizione`, `schede_ui`, `scrivi_orologio`, icona `tutte` |
| `src/ponte/con_moduli.rs` | 2, 4, 6, 7, 8 | `misura_serve`, schede, ordine, prestito |
| `src/ponte.rs`, `src/ponte/con_claude.rs`, `src/ponte/con_coda.rs` | 4, 6, 7, 8 | callback, `vista_cambiata`, destinazioni |
| `ui/guscio/panoramica.slint`, `ui/guscio/carta.slint` | 2, 3, 7, 8 | posti per pagina, puntini, scivolo, segno del prestito |
| `ui/guscio/cornice.slint` | 4 | conteggio e secondo divisore |
| `ui/pannello.slint`, `ui/voci.slint` | 2–8 | stato della pagina, tasti, menu |
| `ui/impostazioni.slint` | 6 | gruppo «MODULI» |
| `ui/guscio/benvenuto.slint`, `src/ponte/con_benvenuto.rs` (test) | 9 | cinque righe |
| `assets/icone/lucide/layout-grid.svg` | 4 | icona di «Tutte le app» (Lucide, ISC) |
| `src/test_ui.rs`, `CHANGELOG.md` | tutti | prove e novità |

---

### Task 1: pagine e salti, funzioni pure

**Files:** Modify `src/moduli/mod.rs` (`prove`), `src/moduli/panoramica.rs`, `src/moduli/registro.rs` (`coperta`), `src/pannello.rs` (`composizione`), `CHANGELOG.md`. Test negli stessi file.

**Interfaces — Consumes:** `POSTI = 8`, `PER_RIGA = 4`, `ordine_tab`, `Composizione`. **Produces:**
```rust
pub fn pagine(moduli: usize) -> usize;                               // 0 moduli → 1
pub fn carte_della_pagina(pagina: usize, moduli: usize) -> std::ops::Range<usize>; // pagina riportata nei limiti
pub fn coperta(k: usize, moduli: usize, voce: bool) -> bool;         // voce && moduli > PER_RIGA && k % POSTI < PER_RIGA
pub struct Composizione { /* campi di oggi */ pub pagina: usize }    // ignorata nell'Orologio
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Gesto { Destra, Sinistra, Su, Giu, PaginaSu, PaginaGiu }    // indici 0…5 per Slint: Gesto::da_indice(i32) -> Option<Gesto>
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Salto { pub pagina: usize, pub fuoco: i32 }               // fuoco −1: nessuna carta raggiungibile, decide il pannello
pub fn naviga(c: &Composizione, attuale: i32, gesto: Gesto) -> Option<Salto>; // None: il gesto non fa niente
```

`ordine_tab` in Griglia prende le sole carte di `carte_della_pagina`, senza le coperte. `composizione(p)` mette `pagina: 0` fino al Task 2.

Regole di `naviga` in Griglia (`c.tessere == None`):
- **→ / ←:** il bersaglio accanto fra voce e carte, come oggi (corpo → azione → corpo). Dall'ultimo bersaglio della pagina → va al corpo della prima carta raggiungibile della pagina dopo; dal primo ← va al corpo dell'ultima della pagina prima. Senza un'altra pagina: `None`.
- **↓:** dalla voce alla prima carta raggiungibile; dalla prima riga alla stessa colonna della seconda, o all'ultima carta se in quella colonna non c'è; senza una seconda riga nella pagina, o già dalla seconda, `None`. **↑:** dalla seconda riga alla stessa colonna della prima; se è coperta, o si è già nella prima riga, `fuoco: -1` con la voce mostrata e `None` senza.
- **PagGiù / PagSu:** pagina ± 1, `None` ai limiti. Col fuoco su una carta: stessa posizione, o l'ultima carta della pagina; se quella posizione è coperta, la stessa colonna della seconda riga (o l'ultima carta), e `-1` se la seconda riga è vuota. Col fuoco altrove il fuoco non cambia.
- Il fuoco va sempre sul corpo (`2k`), tranne che per →/← dentro la pagina.

Nell'Orologio →/←, ↑ e ↓ fanno quello che fanno oggi e PagSu/PagGiù danno `None`.

- [ ] **Step 1: test che falliscono.** In `panoramica.rs`:
  - `pagine_per_moduli`: `pagine` di 0, 1, 8, 9, 12, 16, 17 → 1, 1, 1, 2, 2, 2, 3; `carte_della_pagina(1, 9) == 8..9`, `(1, 12) == 8..12`, `(5, 9) == 8..9`, `(0, 3) == 0..3`.
  - `coperte_in_ogni_pagina`: con la voce, 12 moduli: coperte 0–3 e 8–11, libere 4–7; con 4 moduli nessuna; senza voce nessuna.
  - `tab_nella_pagina`: 9 moduli tutti con azione, `pagina: 0` → carte 0…15 e mai 16; `pagina: 1` → solo 16 e 17, poi 200; `pagina: 1` con la voce → 100, 101, poi 200, nessuna carta.
  - `frecce_fra_righe_e_pagine`, 12 moduli senza azioni: `(4, Giu) → {0, 12}`; `(12, Su) → {0, 4}`; `(14, Destra) → {1, 16}`; `(16, Sinistra) → {0, 14}`; `(16, Giu)`, `(22, Destra)`, `(0, Sinistra)` → `None`. Con 6 moduli `(6, Giu) → {0, 10}`.
  - `frecce_con_la_voce`, 12 moduli: `(12, Su) → {0, -1}`; `(100, Giu) → {0, 8}`; `(14, Destra) → {1, -1}`.
  - `pag_tiene_la_posizione`: 12 moduli `(4, PaginaGiu) → {1, 20}`, `(12, PaginaGiu) → {1, 22}`, `(5, PaginaGiu) → {1, 20}`, `(200, PaginaGiu) → {1, 200}`, `(16, PaginaGiu) → None`; 9 moduli con la voce `(8, PaginaGiu) → {1, -1}`.
  - `naviga_nell_orologio`: con `tessere: Some([0,2,3,4])`, `(0, Destra) → {0, 4}` e PagGiù `None`.
  - In `registro.rs`, `aspetta_a_pagina_due`: 9 moduli di prova con la voce → la carta 8 dice «Prova 9, Aspetta, modulo 9 di 9», la 4 no.
  - Si aggiornano: `tab_con_otto_moduli` (il ramo con 9 azioni ora vale per la sola pagina 0) e, se serve, `carte_coperte_dalla_voce`.
- [ ] **Step 2:** lanciare `cargo test --workspace --bin assistente moduli::` → non compila (`pagine`, `naviga` mancanti).
- [ ] **Step 3:** implementare; `prove(n)` arriva a `prova12` («Prova 12»). `Registro::coperta` passa `posti.len()` intero.
- [ ] **Step 4:** cancello verde. **Commit** `feat(panoramica): pagine da otto e salti da tastiera, regole (F6, Task 1)`.

### Task 2: la Griglia a pagine

**Files:** Modify `ui/guscio/panoramica.slint`, `ui/pannello.slint`, `ui/voci.slint`, `src/pannello.rs` (`composizione`, `collega_fuoco`), `src/ponte/con_moduli.rs` (`misura_serve`), `src/test_ui.rs`, `CHANGELOG.md`.

**Interfaces — Consumes:** Task 1. **Produces:**
```slint
// voci.slint
export struct SaltoUi { valido: bool, pagina: int, fuoco: int }
// pannello.slint
out property <int> pagina-mostrata;      // da 0; sempre 0 nell'Orologio
out property <int> pagine;               // 1 nell'Orologio
callback naviga(int, int) -> SaltoUi;    // (fuoco, indice di Gesto)
function volta(gesto: int);              // tutti i cambi di pagina passano di qui
// Panoramica
in property <int> pagina;
in property <int> totale;                // tutti i moduli della Griglia
```

- `righe`, `colonne` e `x0` della Griglia dipendono da `totale`, non dalle carte della pagina: a pagina 2 la carta 8 sta dove sta la 0, e il resto è vuoto. `p0…p7` hanno `k: pagina * 8 + j`.
- Nel pannello i limiti `2 * Bersagli.posti` diventano `2 * moduli.length`; `carta-c-e`, `prima-carta` e `ultima-carta` guardano la pagina mostrata; `prima-carta` dà −1 se la voce copre tutte le carte della pagina.
- `volta` chiama `naviga(fuoco, gesto)`, cambia pagina e porta il fuoco con `sposta-fuoco-voce`; con `fuoco: -1` va a `bersaglio-iniziale-voce()` se c'è la voce, altrimenti a `prima-carta()`. Mai «Consenti».
- PagSu e PagGiù solo nella Panoramica in Griglia, senza modificatori, anche col fuoco sulla barra (che resta lì). Altrove `reject`, come oggi. `freccia` nella Panoramica usa `naviga`.
- Al cambio di pagina il pannello chiama `panoramica-mostrata-cambiata()`: Rust ricontrolla `misura_serve`, che ora chiede che la carta sia nella pagina mostrata.
- `apri("panoramica")` riporta a pagina 0 (D2). Un pannello nuovo parte da 0, e così la griglia di passaggio ogni volta che la si apre (`tutte-le-app-scelta`).
- **Puntini:** solo con `pagine > 1`, centrati, da y 269 a 275 del pannello (il corpo finisce a 268, la barra comincia a 276); 6 × 6, quello acceso 18 × 6, colori come i passi del benvenuto. Un solo nodo per Narrator, di testo: «Pagina 1 di 2». Non si cliccano.

- [ ] **Step 1: test che falliscono** in `test_ui.rs`, con `carte_di_prova(n, voce)`:
  - `griglia_nove_moduli_due_pagine`: 8 carte agli stessi posti di `carte_di_prova(8, false)`; PagGiù → una carta sola, stesse coordinate della carta 0, nome che finisce con «modulo 9 di 9»; «Pagina 2 di 2» con ruolo testo; ora piccola nella riga alta anche qui.
  - `griglia_dodici_moduli`: pagina 2 con 4 carte sulla prima riga, stesse coordinate di 0–3.
  - `otto_moduli_niente_puntini`: nessun «Pagina …», PagGiù non cambia niente, posti uguali a prima.
  - `puntini_fra_corpo_e_barra`: ogni puntino fra y 268 e y 276, il gruppo centrato; la regola di `carte_tutte_della_stessa_misura` (niente scende nella fascia della barra) vale anche con 9 moduli.
  - `tasti_fra_le_pagine`: 12 moduli; →, ←, ↑, ↓, PagSu, PagGiù danno i fuochi delle tabelle del Task 1, letti con `etichetta_col_fuoco`; Tab dall'ultima carta di pagina 2 va alla scheda «Panoramica».
  - `voce_a_pagina_due`: 9 moduli a pagina 2, arriva `permesso_corto()`: la voce copre la prima riga, il fuoco è su «Nega», Tab → «Consenti» → la barra; risolto il permesso, il fuoco va alla carta 8. Con 12 moduli la carta 8 dice «Aspetta».
  - `voce_a_pagina_due_non_consente`: a pagina 2, Invio e Spazio su «Consenti» non fanno niente, solo Ctrl+Invio esatto; PagSu e PagGiù non portano mai il fuoco su «Consenti».
  - `moduli_calati_riportano_la_pagina`: da 9 a 8 moduli stando a pagina 2 col fuoco sulla carta 8 → pagina 1, fuoco sulla carta 7.
  - `ritorno_alla_panoramica`: da pagina 2 si apre la carta 8; Backspace → pagina 2, fuoco sulla carta 8; scheda Panoramica → pagina 1.
  - `tutte_le_app_a_pagine`: Orologio con `registro_prove(12, &[])` → «Tutte le app» mostra la Griglia con due pagine, sempre dalla prima, anche dopo averla lasciata a pagina 2 tornando all'Orologio; dall'Orologio PagGiù non fa niente.
  - In `con_moduli.rs`, `misura_solo_nella_pagina_mostrata`: un modulo vivo al nono posto con la misura → timer spento a pagina 1, acceso a pagina 2, spento tornando indietro.
- [ ] **Step 2:** rossi. **Step 3:** implementare, cambio secco (lo scivolo è del Task 3).
- [ ] **Step 4:** cancello verde. **Commit** `feat(panoramica): Griglia a pagine con i puntini (F6, Task 2)`.

### Task 3: scivolo, rotellina e trascinamento

**Files:** Modify `ui/guscio/panoramica.slint`, `ui/guscio/carta.slint`, `ui/pannello.slint`, `src/test_ui.rs`, `CHANGELOG.md`.

**Interfaces — Consumes:** `volta(gesto)`, `pagina`, `Moto.pagina` (280 ms), `Movimento.ridotto`. **Produces:** `Panoramica`: `out property <bool> in-cambio`, `out property <length> scarto-pagina`, `callback volta(int)`; `Posto`: `in property <bool> ferma` (niente clic, azione, pressione né richiesta di fuoco).

- La pagina nuova parte da ±760 px (corpo 752 + spazio 8) e arriva a 0; quella che esce è uno strato di `CartaVista` senza bersagli né nodi per Narrator, in un `if` vero solo durante il cambio. Il ritaglio al corpo vale solo durante il cambio. Si riusa il modo di `scarto-contenuto` / `in-arrivo` (`ui/pannello.slint`): il `Timer` gira solo i 16 ms iniziali.
- **Il fuoco passa sempre da `tasti`:** `ferma` toglie la richiesta di fuoco per la durata del cambio (almeno un giro del `Timer` anche col movimento ridotto) e alla fine la carta la rifà. Senza, a parità di posizione il fuoco resterebbe sullo stesso elemento e Narrator potrebbe tacere.
- Col movimento ridotto niente scivolo né strato: la pagina cambia subito.
- PagGiù premuto durante il cambio vale: si va subito alla pagina dopo, da dove si è.
- **Rotellina:** una `TouchArea` sotto i posti, `scroll-event` col resto a 30 px per scatto come `PulsanteVolume`; durante il cambio gli scatti si ignorano e il resto si azzera. Giù o destra = pagina dopo. Vale anche sopra la voce; non attraversa il menu né la ricerca aperti.
- **Trascinamento:** `SwipeGestureHandler` attorno ai soli posti (la voce resta fuori), `enabled` solo in Griglia con `pagine > 1`, `handle-swipe-left` e `-right`; al `swiped` volta se |dx| ≥ 60 px. Ritarda di 100 ms (`FORWARD_DELAY` di Slint) il «premuto» ai figli: per questo con una pagina sola è spento.

- [ ] **Step 1: prova della tecnica.** `nove_moduli_clic_come_prima`: con 9 moduli il clic apre la carta, il clic sull'azione la esegue una volta sola, «tieni premuto» su una carta delicata parte e si completa. Se `SwipeGestureHandler` non lo permette, il trascinamento si fa con gli eventi della `TouchArea` sotto i posti, e lo si scrive nel rapporto.
- [ ] **Step 2: test che falliscono:**
  - `cambio_pagina_scivola`: subito dopo PagGiù `scarto-pagina` = 760 px, a metà fra 0 e 760, dopo 280 ms = 0; PagSu parte da −760; la voce e i puntini non si spostano.
  - `cambio_pagina_senza_movimento`: `Movimento.ridotto` → `scarto-pagina` sempre 0 e nessuno strato.
  - `a_riposo_nessuno_strato`: prima e dopo il cambio nessuna `CartaVista` oltre alle 8 dei posti e `has_active_animations()` falso.
  - `nel_cambio_niente_clic`: clic e Invio a 100 ms non aprono niente; a 300 ms sì. Una pressione delicata in corso si annulla quando si volta.
  - `pag_giu_rida_il_fuoco`: 12 moduli, fuoco sulla carta 1, PagGiù: durante il cambio il fuoco vero è su `tasti`, dopo è sulla carta 9 («modulo 10 di 12»); lo stesso col movimento ridotto.
  - `rotellina_volta`: uno scatto da 30 px = una pagina; due mezzi scatti = una; altri scatti durante il cambio ignorati; ai limiti niente; sopra una carta, sopra la voce e sul vuoto è uguale; sopra il pulsante del volume cambia solo il volume; con 8 moduli niente.
  - `trascinamento_volta`: −80 px → pagina 2, senza aprire la carta da cui parte; −40 px → niente; +80 a pagina 1 → niente; in verticale → niente.
- [ ] **Step 3:** rossi, poi implementare.
- [ ] **Step 4:** foto a metà e a fine scivolo col backend di prova in `.superpowers/sdd/2026-12-29-assistente-f6-scala/foto/`, confrontate con `tc-griglia-12-p2.png` (che è la griglia aperta dall'Orologio, D5) e descritte nel rapporto. Cancello verde. **Commit** `feat(panoramica): il cambio pagina scivola, rotellina e trascinamento (F6, Task 3)`.

### Task 4: barra fino a sei moduli, «ha una pagina» a parte

**Files:** Create `assets/icone/lucide/layout-grid.svg`; Modify `src/pannello.rs`, `src/moduli/panoramica.rs`, `src/moduli/registro.rs`, `src/ponte.rs`, `src/ponte/con_moduli.rs`, `src/ponte/con_coda.rs`, `ui/voci.slint`, `ui/guscio/cornice.slint`, `ui/guscio/panoramica.slint`, `ui/pannello.slint`, `src/test_ui.rs`, `CHANGELOG.md`.

**Interfaces — Produces:**
```rust
// panoramica.rs
pub const MODULI_DOCK: usize = 6;
pub const TUTTE: &str = "tutte";                       // id della scheda, mai di un modulo
pub fn nome_tutte(moduli: usize) -> String;            // «Tutte le app, 12 moduli»
// pannello.rs
pub(crate) struct Schede { pub voci: Vec<SchedaBarraUi>, pub attiva: i32 }   // −1: nessuna accesa
pub(crate) fn schede_ui(registro: &Registro, vista: &str, salvata: ModoPanoramica, di_passaggio: bool) -> Schede;
// registro.rs
pub fn ha_pagina(&self, id: &str) -> bool;             // acceso e con pagina
```
```slint
// SchedaBarraUi: conteggio: string («12», vuoto per le altre)
// ModuloUi e CompattoUi: con-pagina: bool
// pannello.slint: in property <int> scheda-attiva;
```

- `schede_ui`: Panoramica, i primi 6 moduli con pagina, poi «Tutte le app» solo con `salvata == Orologio` e più di 6 moduli con pagina. Conta la modalità salvata, non quella di passaggio: altrimenti la scheda sparirebbe usandola.
- Accesa: la scheda della vista; con la griglia di passaggio «Tutte le app», se c'è, altrimenti la Panoramica; con la pagina di un modulo senza scheda «Tutte le app», se c'è, altrimenti nessuna.
- Disegno: secondo divisore prima di «Tutte le app», icona, e a riposo il totale accanto in mono; accesa, «TUTTE LE APP» nella capsula. `geometria_schede` ne tiene conto.
- Il nome per Narrator è `nome_tutte(n)` **identico** sulla scheda e nella fascia (§5.7), senza «scheda 8 di 8». Le altre schede contano solo Panoramica e moduli.
- Premere la scheda (clic, Invio, frecce della barra, Narrator) porta alla Panoramica in griglia di passaggio, anche dalla pagina di un modulo; premerla quando è già lì non fa niente.
- In Slint `scheda-di(...)` serve solo a trovare una scheda. «Ha una pagina» si legge da `con-pagina`; `posizione(v)` di un modulo senza scheda sta dopo l'ultima (scorrimento da destra); `fuoco-dock` senza scheda va a 0. Per la Coda decide Rust: `destinazione` è vuota se il modulo non ha una pagina aperta oggi, e Slint non ricontrolla.

- [ ] **Step 1: test che falliscono.**
  - `schede_al_piu_sei`: `prove(n)` con pagina: Griglia n = 6, 7, 12 → 7 schede; Orologio n = 6 → 7, n = 7 → 8 con l'ultima `tutte`, conteggio «7»; n = 12 → «12». Musica e Mail non contano nel 6 ma contano nel totale.
  - `scheda_accesa`: un caso per ogni regola di «Accesa», più `coda` → −1.
  - `geometria_con_tutte`: nessuna sovrapposizione, in ogni vista le schede stanno ad almeno 8 px da ricerca e volume (come `dock_con_agenda_nella_barra`), anche con «TUTTE LE APP» accesa.
  - `modulo_senza_scheda_si_apre`: 8 moduli di prova, si apre `prova8` **da ogni ingresso**: carta della Griglia, compatto, ricerca (`vai-alla-vista`), «vai» di una riga della Coda, pillola (`chiedi_vista`); ogni volta `vista == "prova8"`, scorrimento da destra, Backspace torna alla Panoramica e il fuoco non si perde.
  - `casa_senza_scheda`: con Casa al settimo posto e luci accese, la carta apre Casa sul filtro «Luci accese».
  - `modulo_senza_pagina_resta_senza`: Musica e Mail chiamano `corpo-carta`; una destinazione verso un modulo spento non fa niente.
  - `tutte_le_app_dalla_barra`: Orologio con 7 moduli: dalla pagina di `prova1` la scheda porta alla griglia di passaggio e resta accesa; la scheda Panoramica riporta l'Orologio; la configurazione resta `orologio`; Tab la raggiunge dopo la sesta scheda.
  - `registro_vero_senza_tutte`: coi moduli di oggi le schede sono 7 su Windows e 6 altrove, nelle due modalità.
  - **Aiutanti di `test_ui.rs`:** `schede_di` e `schede` prendono `Schede::voci`; `pannello()` e chi oggi cambia le schede in `on_vista_cambiata` scrivono anche `scheda-attiva`, che prima Slint calcolava da sé.
  - **Si aggiornano**, perché il nome cambia o l'ottavo modulo ora si apre: `tutte_le_app_mostra_la_griglia`, `orologio_compatti_nella_fascia` (l'ottavo compatto apre `prova8`), `orologio_quattro_moduli_invariato`, `orologio_scritto_dal_ponte`, `modulo_senza_pagina_senza_scheda`, `ogni_app_del_registro_ha_la_sua_icona`, `dock_con_focus`, `dock_con_agenda_nella_barra`.
- [ ] **Step 2:** rossi. **Step 3:** implementare; `scheda-attiva` si scrive in `scrivi_schede`, chiamata anche da `panoramica-mostrata-cambiata`.
- [ ] **Step 4:** cancello verde. **Commit** `feat(pannello): barra fino a sei moduli e Tutte le app col totale (F6, Task 4)`.

### Task 5: Ctrl+0…6

**Files:** Modify `ui/pannello.slint`, `src/test_ui.rs`, `CHANGELOG.md`.

**Interfaces — Consumes:** `schede`, `apri(i, id)`, `alt-premuto()`.

- In `capture-key-pressed`, accanto a Ctrl+K e quindi dopo menu, giro, ricerca e caselle di testo. `0` = Panoramica (pagina 1, modalità salvata), `n` = la scheda in posizione n, mai «Tutte le app». Il fuoco va al contenuto, come da un risultato della ricerca.
- Maiusc non conta (tastiere dove le cifre lo vogliono); Alt, AltGr e Win escludono; la ripetizione automatica non fa niente. Con un permesso aperto nel dettaglio il tasto vale, come il clic sulla scheda. Senza una scheda in quella posizione il tasto si consuma e non succede niente. Le cifre senza Ctrl aprono ancora la ricerca.

- [ ] **Step 1: test che falliscono:** `ctrl_cifra_apre_la_scheda` (0…6 con 6 moduli di prova, anche da dentro una pagina), `ctrl_cifra_segue_l_ordine` (config con `prova3` in testa → Ctrl+1 apre `prova3`), `ctrl_cifra_esclusioni` (AltGr con `on_alt_premuto(|| true)`, Ctrl+Alt, Ctrl+Win, ripetizione, Ctrl+7, Ctrl+6 con 4 moduli, menu aperto, ricerca aperta, giro aperto, casella di Agenti e campo Cerca col fuoco: la vista non cambia), `ctrl_zero_riporta_l_orologio` (dalla griglia di passaggio), `cifra_senza_ctrl_apre_la_ricerca`, `ctrl_cifra_non_consente` (dalla voce col fuoco su «Consenti» nessuna decisione parte).
- [ ] **Step 2:** rossi. **Step 3:** implementare. **Step 4:** cancello verde. **Commit** `feat(pannello): Ctrl+0…6 per Panoramica e moduli (F6, Task 5)`.

### Task 6: ordine dei moduli in Impostazioni

**Files:** Modify `src/moduli/registro.rs`, `src/moduli/modulo.rs`, `src/ponte/con_moduli.rs`, `src/ponte.rs`, `ui/voci.slint`, `ui/impostazioni.slint`, `src/test_ui.rs`, `CHANGELOG.md`.

**Interfaces — Produces:**
```rust
// registro.rs
fn riscrivi(config: &[ConfigModulo], moduli: &[&'static Identita], ordine: &[&'static Identita]) -> Vec<ConfigModulo>; // estratta da `con_attivo`, che la usa: `fissato`, `attivo`, `extra`, sconosciuti, voci senza id
pub fn sposta(config: &[ConfigModulo], moduli: &[&'static Identita], id: &str, su: bool) -> Vec<ConfigModulo>;
// modulo.rs
pub fn righe_ordine(config: &[ConfigModulo], moduli: &[&'static Identita]) -> Vec<RigaOrdineUi>;
// con_moduli.rs
pub fn sposta_modulo(&self, id: &str, su: bool);
```
```slint
export struct RigaOrdineUi { id: string, nome: string, descrizione: string, spegnibile: bool, acceso: bool, primo: bool, ultimo: bool }
// FinestraImpostazioni: sostituisce moduli-spegnibili
in property <[RigaOrdineUi]> moduli-ordine;
callback sposta-modulo(string, bool);   // id, su
```

- **Modello separato.** `interruttori_moduli` resta al benvenuto (solo spegnibili); Impostazioni riceve `moduli-ordine`. Le due liste si riscrivono insieme in `scrivi_interruttori`.
- `sposta` scambia il modulo col vicino **fra i moduli che esistono qui**, accesi o spenti; gli sconosciuti restano al loro posto; `claude` diventa `agenti`; `fissato`, `attivo` ed `extra` seguono il modulo; le voci senza id vanno in coda (D15). Ai limiti, o con un id sconosciuto, l'ordine non cambia e non si salva.
- `sposta_modulo`: `aggiorna_config` → `ricostruisci` → `moduli_scrivi` → `aggiorna_umore_a` → `scrivi_interruttori`. Nessun modulo si avvia o si ferma. Se la configurazione non è stata letta (`NonLetta`) non si scrive su disco: è il comportamento di `aggiorna_config`, da non aggirare. Col pannello aperto il fuoco segue il modulo, non il posto.
- **Riga:** la `CardRiga` di oggi con `PulsanteIcona` «Su» e «Giù» (`Icone.su`, `Icone.giu`, 32 × 32, spenti sul primo e sull'ultimo) e, per gli spegnibili, l'interruttore. Nomi: «Sposta su Agenda», «Sposta giù Agenda». Alt+↑/↓ da qualunque comando della riga fa lo stesso.
- **Il fuoco segue il modulo spostato**, sullo stesso comando; arrivato in cima o in fondo passa all'altra freccia. La riga resta in vista (`porta-in-vista`).
- Sotto «MODULI»: «I primi sei con una pagina stanno nella barra, i primi quattro sono le tessere dell'Orologio. Lo stesso ordine vale nella pillola.» Una regione `polite` dice dopo ogni spostamento «Agenda, 3 di 8».
- Si corregge il commento di `modulo.rs` che rimanda a F6 la gestione degli altri quattro moduli (D7).
- Descrizioni nuove: `agenti` «Le sessioni di Claude Code e i permessi da dare.», `casa` «Luci, clima e scene di Home Assistant.», `pc` «Processore, memoria, rete e volume di questo PC.», `collegamenti` «Le pagine che apri più spesso.»

- [ ] **Step 1: test che falliscono.** In `registro.rs`: `sposta_su_e_giu`; `sposta_ai_limiti_non_cambia`; `sposta_conserva_gli_sconosciuti` (config `[agenti, futuro{extra}, casa, pc]`, `casa` su → `casa, futuro, agenti` con `futuro` al secondo posto e i suoi campi); `sposta_claude_diventa_agenti` (col suo `fissato: false`); `sposta_un_modulo_spento` (resta spento); `voci_senza_id_conservate` (anche con `con_attivo`); `sposta_con_config_vuota`. In `con_moduli.rs`: `ordine_salvato_e_subito_vero` (carte, schede, tessere, ricerca, `ordine_id`; a pannello aperto il fuoco resta sul modulo spostato, non sul posto), `ordine_con_config_non_letta` (file rovinato identico byte per byte), `ordine_non_avvia_moduli`. In `test_ui.rs`: `ordine_in_isola` (tutte le righe, ruoli, nomi, interruttore solo sugli spegnibili, frecce spente ai limiti), `due_su_di_fila_spostano_lo_stesso_modulo`, `alt_frecce_spostano`, `ordine_nessun_testo_tagliato` (620 × 560 e larghezza minima). Si aggiorna `interruttori_in_isola` al modello nuovo: restano l'interruttore di Focus e Musica e «Agenti, Casa, PC e Collegamenti non hanno un interruttore».
- [ ] **Step 2:** rossi. **Step 3:** implementare.
- [ ] **Step 4:** foto del gruppo, guardata. Cancello verde. **Commit** `feat(impostazioni): ordine dei moduli (F6, Task 6)`.

### Task 7: prestito di tessera, le regole

**Files:** Modify `src/moduli/panoramica.rs`, `src/moduli/registro.rs`, `src/pannello.rs` (`scrivi_orologio`), `src/ponte.rs` (`scegli_panoramica`), `src/ponte/con_moduli.rs`, `src/ponte/con_claude.rs` (`vista_cambiata`), `ui/pannello.slint`, `ui/guscio/panoramica.slint`, `ui/guscio/carta.slint`, `src/test_ui.rs`, `CHANGELOG.md`.

**Interfaces — Consumes:** `dividi_orologio`, `Tono::priorita`, `con-pagina`. **Produces:**
```rust
// panoramica.rs
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Prestito { pub ospite: &'static str, pub cede: &'static str }
pub fn decidi_prestito(registro: &Registro) -> Option<Prestito>;      // pura; tiene l'ospite di adesso se vale ancora
pub fn torna_da(ospite: &str) -> String;                              // «ad Agenda», «a Mail»: «ad» davanti ad a/A
// DivisioneOrologio: + pub ospite: Option<usize> (indice del modulo)
// registro.rs
pub fn prestito(&self) -> Option<Prestito>;
pub fn usa_prestito(&mut self, p: Option<Prestito>) -> bool;          // vero se cambia
pub fn visto(&mut self, id: &str);                                    // escluso finché il tono è ≥ 4
```
```slint
in property <int> ospite: -1;    // pannello e Panoramica: indice del modulo ospite
in property <bool> in-prestito;  // Posto e CartaVista
```

Regole (§5.5), tutte in `decidi_prestito`:
1. Servono più di 4 moduli e 4 tessere. Posto: sempre il 4°.
2. Il 4° è `Calmo` o `Vuoto` (D10), anche per tenere un prestito già in corso.
3. Ospite: senza tessera, `priorita() ≥ 4`, non è `modulo_voce()`, non è fra i `visto`.

Il risultato entra in `dividi_orologio` come **dato già deciso**: i toni che cambiano a pannello aperto non lo toccano. Si decide solo in `moduli_nel_pannello`, dopo i riassunti e `modulo_della_voce`, e solo con l'Orologio salvato. Finisce in cinque casi: la decisione dell'apertura dopo; `vista_cambiata` sulla pagina dell'ospite (con `visto`); uno dei due moduli si spegne; l'ordine cambia e chi ha ceduto non è più il quarto fissato; si sceglie la Griglia. `corpo_carta` di un ospite senza pagina chiama solo `visto` (D12). `visto` si toglie quando `aggiorna` o `livelli_voci` portano il tono sotto 4.

Compatti: chi ha ceduto è il primo, valore «tornerà qui», Narrator «Mail, ha ceduto il posto ad Agenda, modulo 8 di 8»; se ha un tono da dire, valore = parola del tono e Narrator «Mail, guarda presto, ha ceduto il posto ad Agenda, modulo 8 di 8». L'ospite non dà un compatto. `altri` conta gli esclusi dai 3 posti.

Tessera ospite: «in prestito» al posto della capsula, nel colore del tono, etichetta col nome breve. Gli id restano quelli del modulo ospite. Nella griglia di passaggio il segno non c'è.

Quando `tessere[3]` cambia col fuoco sulla vecchia tessera, il fuoco va al corpo della nuova quarta: `changed carte` da solo non basta, perché il numero non cambia.

- [ ] **Step 1: test che falliscono.** In `panoramica.rs`:
  - `prestito_solo_al_quarto_posto`: 6 moduli, il 6° Guarda, il 4° Calmo → tessere 1, 2, 3, 6; con 4 moduli `None`; con 5 moduli di cui 2 non fissati (3 tessere) `None`.
  - `prestito_solo_se_il_quarto_e_calmo`: tabella del 4°: Calmo e Vuoto → sì; Attivo, Fatto, Fermo, Guarda, Errore, Aspetta → no.
  - `prestito_chi_puo_essere_ospite`: Guarda, Errore, Aspetta sì; Fatto, Attivo, Fermo no; Aspetta batte Guarda; Guarda ed Errore a pari merito → il primo nell'ordine.
  - `prestito_mai_doppione_della_voce`: il modulo della voce mostrata non è ospite; se ce n'è un altro, tocca a lui.
  - `prestito_tiene_l_ospite`: ospite Guarda e un altro sale ad Aspetta → resta; l'ospite scende a Fatto → cambia.
  - `prestito_visto_non_torna`: dopo `visto` niente; tono a Calmo e di nuovo Guarda → di nuovo ospite.
  - `chi_ha_ceduto_nei_compatti`: primo dei tre, i due testi, «ad Agenda» e «a Mail»; l'ospite non è un compatto; con altri tre moduli da dire `altri == 1`.
  - In `con_moduli.rs`: `prestito_deciso_solo_all_apertura`; `prestito_fermo_a_pannello_aperto` (tono che sale: tessere uguali; ospite che scende: tessere uguali, alla riapertura torna); `prestito_finisce_aprendo_l_ospite` (dalla tessera, dalla barra, dalla ricerca, dalla pillola); `prestito_di_mail_finisce_alla_riapertura`; `prestito_e_modulo_spento` (ospite, poi chi ha ceduto); `prestito_e_ordine_cambiato`; `niente_prestito_in_griglia` (anche passando dall'Orologio alla Griglia a pannello aperto).
  - In `test_ui.rs`: `tessera_in_prestito` (posto 604, 184; «in prestito» dentro la tessera e senza coprire l'etichetta, col nome breve più lungo dei moduli veri e di prova); `fascia_piena_col_prestito` (chi ha ceduto + 2 compatti + «+N» + avvisi + «Tutte le app», in fila e dentro il corpo, con `in_fila_nella_fascia`); `quarta_tessera_cambia_col_fuoco`.
- [ ] **Step 2:** rossi. **Step 3:** implementare.
- [ ] **Step 4:** cancello verde. **Commit** `feat(panoramica): prestito della quarta tessera (F6, Task 7)`.

### Task 8: «Tieni qui» e «Rimetti …»

**Files:** Modify `src/moduli/panoramica.rs`, `src/moduli/registro.rs`, `src/ponte/con_moduli.rs`, `src/ponte.rs`, `src/pannello.rs`, `ui/guscio/carta.slint`, `ui/guscio/panoramica.slint`, `ui/pannello.slint`, `src/test_ui.rs`, `CHANGELOG.md`.

**Interfaces — Consumes:** `registro::riscrivi` (Task 6), Task 7. **Produces:**
```rust
pub const PRESTITO: i32 = 370;                        // panoramica.rs; Bersagli.prestito in Slint
// Composizione: + pub ospite: Option<usize>; in ordine_tab 370 segue corpo e azione dell'ospite
pub fn con_ospite(config: &[ConfigModulo], moduli: &[&'static Identita], ospite: &str, cede: &str) -> Vec<ConfigModulo>; // registro.rs
pub fn prestito_scelto(&self, voce: &str);            // con_moduli.rs: "tieni" | "rimetti"
```

- «in prestito» diventa un pulsante, un posto fisso della `Panoramica`: area alta 32, larga il testo più 8 px per lato, nell'angolo in alto a destra della quarta tessera. Nome: «Agenda, in prestito al posto di Mail», `accessible-expandable`.
- Il menu è un secondo `MenuScuro` con due voci scritte da Rust: «Tieni qui» e «Rimetti Mail» (nome intero). Stessi tasti del menu «⋯»: i due rami di `capture-key-pressed` diventano uno. Esc o un clic fuori chiudono solo lui e il fuoco torna sul pulsante. I due menu non stanno mai aperti insieme; se il prestito finisce a menu aperto, il menu si chiude.
- **«Tieni qui»:** `con_ospite` toglie l'ospite dall'ordine, lo rimette subito prima di chi ha ceduto e gli mette `fissato: true`; si salva e il prestito finisce. La tessera resta dov'è, senza segno.
- **«Rimetti …»:** `visto(ospite)` e fine del prestito, subito. In tutti e due i casi il fuoco va al corpo della quarta tessera; la guardia contro il doppio clic è quella della voce nuova (il secondo clic non apre la tessera appena tornata).

- [ ] **Step 1: test che falliscono:** `con_ospite_mette_prima_di_chi_cede`; `con_ospite_non_fissato_piu_in_alto` (6 moduli, il 2° non fissato è l'ospite, cede il 5°: dopo, le tessere sono 1, 3, 4, 2); `con_ospite_conserva_gli_sconosciuti`; `tab_passa_dal_prestito` (corpo → azione → 370 → compatti); `menu_del_prestito_da_tastiera` (Invio apre, ↓, Invio su «Rimetti Mail», fuoco sulla quarta; Esc torna al pulsante e il pannello resta aperto); `tieni_qui_si_salva` (config, tessere, niente segno, vale alla riapertura); `rimetti_non_si_ripete` (riaprendo con lo stesso tono niente prestito); `menu_dentro_il_pannello`; `doppio_clic_su_rimetti`; `menu_si_chiude_se_il_prestito_finisce`; costanti di `Bersagli` uguali a Rust (test esistente).
- [ ] **Step 2:** rossi. **Step 3:** implementare.
- [ ] **Step 4:** foto della tessera e del menu, confrontate con `tc-pan-12.png`. Cancello verde. **Commit** `feat(panoramica): Tieni qui e Rimetti nella tessera in prestito (F6, Task 8)`.

### Task 9: benvenuto con cinque interruttori

**Files:** Modify `ui/guscio/benvenuto.slint`, `src/ponte/con_benvenuto.rs` (solo test), `src/test_ui.rs`, `CHANGELOG.md`.

**Interfaces — Consumes:** `Ponte::interruttori_moduli` (il modello che `con_benvenuto::ordine` conta per Tab e da cui il gesto legge la riga), `BersagliBenvenuto.modulo`. **Produces:** niente di nuovo.

- Requisito: cinque righe con nome, descrizione e interruttore dentro i 252 px del corpo, niente tagliato. Si parte da 36 px a riga da 5 in su, 44 fino a 4 (con 4 nessun pixel cambia); se 36 non basta, le righe scorrono e quella col fuoco resta in vista.
- Nei test le righe sono scritte a mano, uguali su ogni sistema (fuori da Windows lo spegnibile vero è solo Focus), e vanno messe **nel modello del ponte** dopo l'ultima `scrivi_interruttori`: messe solo nella proprietà del pannello, Tab non le conterebbe.

- [ ] **Step 1: test che falliscono:** `cinque_moduli_nel_giro`: il passo 3 con Focus, Musica, Agenda, Mail (nomi e descrizioni veri) e un quinto finto («Documenti», «Crea e rivedi documenti con Claude.»): nessun testo tagliato, sovrapposto o fuori dal corpo (stessi controlli di `i_cinque_passi_senza_testo_tagliato`), interruttori uno sotto l'altro, l'ultimo sopra la riga dei pulsanti, `BersagliBenvenuto.modulo + 4` preso da Tab. `quattro_moduli_come_prima`: le prime quattro, righe alte 44.
- [ ] **Step 2:** rossi. **Step 3:** implementare. **Step 4:** foto del passo con 5, guardata. Cancello verde. **Commit** `feat(benvenuto): posto per cinque moduli (F6, Task 9)`.

### Task 10: chiusura

- [ ] **Step 1: revisione finale** (coordinatore): due revisori su tutta la fetta, uno su funzioni e testi, uno su tastiera, Narrator, permessi e configurazione; una sola ondata di correzioni e una ri-revisione.
- [ ] **Step 2: misure** come in H4: build release in `target\agente`, BASE = il commit prima del Task 1, 4 giri da 3 corse da 60 s, ordine che ruota, medie dal secondo 10, `tools/misura.ps1`. Due casi: pillola a riposo e pannello aperto fermo sulla Panoramica. Soglie: +0,2 MB, 0,05 %. Numeri nel CHANGELOG.
- [ ] **Step 3: test finale.** In `docs/superpowers/test-finale-isola.md` una sezione «F6 — Scala» con le stesse parti delle altre:
  - **Da provare**, coi moduli veri: ordine in Impostazioni (mouse, Alt+↑/↓, Narrator) e suo effetto su carte, barra e pillola; Ctrl+0…6, anche dal tastierino, con Bloc Maiusc e con AltGr; ↑/↓ fra le due righe; Orologio con l'Agenda in prestito (impegno a meno di 10 minuti, quarta tessera calma), «Tieni qui», «Rimetti …», ritorno dopo l'apertura; Mail in prestito, che torna alla riapertura; configurazione di prima di F6 riaperta senza perdite.
  - **Da sapere:** le pagine e «Tutte le app» nella barra oggi non si vedono, perché i moduli sono 8 e quelli con una scheda 6: si provano dal vivo con Documenti (H5). Fin lì le coprono i test coi moduli finti.
  - **Da decidere:** 1) in Griglia il settimo modulo con pagina non ha una scheda né «Tutte le app» (D5): va bene, o la mettiamo anche lì? 2) l'ordine vale anche per la pillola (D9)? 3) le parti di §5.7 non costruite (D8): ne serve qualcuna? 4) con 7–8 moduli la frase della fascia può cedere il posto (G0): va bene?
  - **Decisioni prese a nome di Paolo:** D1–D16 e i Ruling del registro.

  Il file ha modifiche di un'altra sessione non ancora salvate: si aggiunge solo la propria sezione e si mette in commit solo quella. Se non si riesce a separarla, ci si ferma e lo si dice al coordinatore. **Commit** `docs: chiusura di F6, misure e test finale (F6, Task 10)`.
- [ ] **Step 4** (coordinatore): scansione dei commit, push di `v3-assistente`, CI verde su Windows, Ubuntu e macOS, pulizia di `target\agente`.

## Che cosa trova H5

- Documenti si aggiunge a `moduli/mod.rs` con `pagina: true`, a `modulo::spegnibile` e a `modulo::descrizione`: nona carta, settima scheda, riga in Impostazioni e interruttore nel giro arrivano da soli.
- **«Spento di serie» oggi non esiste.** `ConfigModulo::attivo` vale vero se manca e si scrive solo se falso: per un modulo spento di serie serve anche scrivere «acceso», altrimenti riaprendo isola tornerebbe spento. È lavoro di H5, qui non si anticipa.
