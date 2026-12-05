# Giro di allineamento grafico di isola — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Allineare tutta isola (pillola, cornice, Panoramica, pagine, ricerca, Coda, Impostazioni, Gestione) al linguaggio visivo scelto e correggere i difetti di uso trovati dagli specialisti. Comprende le priorità Alta, Media e Bassa; le proposte di miglioramento sono escluse.

**Architecture:** Prima un recinto di test e i token mancanti in `Tema`, a resa invariata. Poi i componenti comuni in `componenti.slint`. Dopo, le correzioni area per area, ciascuna una sostituzione su componenti già provati. Le scelte di forma rimaste aperte arrivano dalla tavola di bozze di Paolo e sono scritte nel registro prima del task che le usa.

**Tech Stack:** Rust, Slint `=1.18.1` (renderer Skia software), windows-sys, crate `assistente` e `gestione`.

**Spec:** `docs/superpowers/specs/2026-11-20-assistente-ridisegno-design.md` (§5.2 linguaggio visivo, §5.4 riga alta, §5.6 stati, §5.8 pillola, §11 leggerezza, §13 accessibilità). Le correzioni elencate vengono da `.superpowers/ux/giro-grafico/lista-unica.md`. I valori esatti di ogni voce sono nei rapporti `frontend.md` (sigle FE), `grafico.md` (G) e `uiux.md` (UX) nella stessa cartella. Foto di partenza: `.superpowers/ux/giro-grafico/foto/` con `indice.md`. Bozze approvate: `.superpowers/ux/studio/bozze/screenshot/tc-*.png` e token in `.superpowers/ux/studio/bozze/tc-isola.css`.

## Global Constraints

- **Regole M3 intoccabili**: fuoco iniziale su «Nega»; si consente solo con Ctrl+Invio esatto; armatura di 600 ms; «Consenti» neutro, e solo col testo intero, altrimenti «Apri»; mai «Sempre»; il comando mai nella notifica di Windows. Non cambiare `RegolaPulsanti`, `Inerzia`, né le proprietà `chiede-movimento`, `comparsa`, `delicato` e `tasti-propri` di `Pulsante`, né l'ordine e la posizione di «Nega» e «Consenti». **I corpi e le asserzioni dei test dei permessi non si modificano**: si rilanciano.
- **Geometria della pillola bloccante ferma**: 540 × 40. I pulsanti della pillola (`pillola.slint:692-710`) restano fuori da questo giro.
- **Leggerezza**: nessun timer né animazione continua a riposo; proprietà Slint scritte solo quando cambiano; nessuna sfocatura, vetro od ombra nuova. Le animazioni nuove rispettano `Movimento.ridotto`.
- **Testi**: corpo ≥ 12 px; mono maiuscolo ≥ 11 px. **Bersagli** ≥ 32 px.
- **Colore = stato** (§5.2): l'errore è `errore` (rosa `caldo-3`), mai `caldo-2` («al lavoro») né `caldo-1` («ti aspetta»). Il blu `petalo-3` vale solo per «guarda presto» e per il fatto non visto. L'informazione è neutra (`testo-tenue`).
- **Un bianco per vista**: il bianco (primario) va solo all'azione consigliata della vista; le altre azioni sono grigie (`g3`).
- **Fili**: ogni bordo da 1 px è `Tema.filo-1` (`sul-pixel(1px)`), così a 175 % resta netto.
- **Fonte unica**: niente valori di colore, corpo, raggio, tracking o bordo scritti a mano fuori da `tema.slint`, salvo le eccezioni con nome del test del Task 1.
- **Narrator**: ogni testo visibile che cambia aggiorna anche il nome accessibile che lo legge.
- **Prove**: mai l'Home Assistant vero; input sintetico solo con PostMessage o UI Automation verso il proprio PID; mai clic reali; nessun Invio se il primo piano non è la propria finestra; mai toccare l'isola di Paolo (`%LOCALAPPDATA%\isola-m3-prova`), `%APPDATA%` o `~/.claude`; fermare solo i propri processi per PID; niente `git stash`; niente `sed` per modificare file.
- **Build** da PowerShell, non da Git Bash. Ogni task chiude con `cargo test --workspace` e `cargo clippy --workspace --all-targets -- -D warnings` verdi, più le foto a 100 % e 175 % dell'area toccata in `.superpowers/sdd/<workspace>/task-N-foto/`. Commit locali col trailer del coordinatore; nessun push.

## Review Focus

1. **Peso 700 dei pulsanti**: le larghezze calcolate cambiano e quindi la `x` di «Nega» e «Consenti» in `voce.slint` e `permesso.slint`. Il doppio clic sul bordo e il caso «testo tagliato → Apri» devono comportarsi come prima. Test nel Task 2.
2. **Apertura del pannello a 420 ms**: il fuoco iniziale su «Nega» deve ancora arrivare (`Fuochi.pronti` oggi scatta a 220 ms, `pannello.slint:2469`). Test nel Task 5.
3. **Testi italiani lunghi a 700** (es. «Aggiorna il collegamento», titoli delle voci della Coda) non devono sforare né sovrapporsi a 100 % e a 175 %. Test nei Task 2 e 3.
4. **Fili e anelli a 175 %**: nessun filo sfocato, anello dentro le liste ritagliate esattamente sul bordo. Test nel Task 2.
5. **Movimento ridotto**: col movimento ridotto le animazioni nuove (apertura, conto del tieni premuto) diventano istantanee o sola dissolvenza. Test nei Task 5 e 6.

---

### Task 1: Recinto del tema e token completi (resa invariata)

**Files:**
- Modify: `crates/assistente/ui/tema.slint`, `crates/assistente/ui/guscio/misura.slint`, `crates/assistente/ui/icone.slint` (togliere `Vetro`)
- Modify: i `.slint` coi valori scritti a mano elencati in FE A3 (sostituzione meccanica col token di pari valore)
- Test: `crates/assistente/src/test_ui.rs`

**Interfaces:**
- Produces, in `Tema`:
  - **raggi**: `raggio-xs 6`, `raggio-s 8`, `raggio-pulsante 9`, `raggio-m 10`, `raggio-l 12`, `raggio-riga 12`, `raggio-menu 12`, `raggio-xl 16`, `raggio-carta 20`, `raggio-isola 34`;
  - **corpi**: `testo-valore 18`, `testo-valore-mono 26`, `testo-misura 28`, `testo-orologio 96`, `testo-tessera-piccolo 16`, `testo-tessera 20`, `traccia-titolo -0.27px`, `traccia-valore-mono -0.52px`, `traccia-etichetta` (un valore solo, .08em, per tutte le etichette di gruppo);
  - **pulsanti**: `pulsante-alto 32`, `pulsante-raggio 9`, `pulsante-alto-grande 40`, `pulsante-raggio-grande 12`, `peso-pulsante 700`;
  - **fili e colori**: `filo-1` (= `sul-pixel(1px)`), `cursore-scorrimento #4a4a50`, `riga-scelta-bordo #34343a`;
  - **movimento**: global `Moto` con `breve 120ms`, `capsula 200ms`, `pagina 280ms`, `apri 420ms`, `chiudi 340ms` e la curva `molla` = `cubic-bezier(0.2, 0.9, 0.3, 1.06)`.
- Questo task cambia solo nomi, non valori: i default di `Pulsante` restano 30/10/500 fino al Task 2.

- [ ] **Step 1: Write the failing test** `ui_senza_misure_a_mano`, sul modello di `ui_senza_colori_a_mano` (`test_ui.rs:702`). Vieta nei `.slint` fuori da `tema.slint`:
  - `font-size:`, `border-radius:`, `letter-spacing:` e `border-width:` seguiti da un letterale `px`;
  - `caldo-*` e `petalo-*` usati come colore di stato.

  Eccezioni con nome, in una costante: occhi, glifo della batteria, contorno dell'isola, `colore-collegamento()`, `luce-accesa` / `presa-accesa` per i dispositivi accesi. Il test elenca file:riga di ogni violazione.
- [ ] **Step 2: Run** `cargo test -p assistente ui_senza_misure_a_mano` → FAIL con l'elenco delle violazioni.
- [ ] **Step 3: Implement** i token sopra in `tema.slint`. Sostituisci i letterali con il token di pari valore (resa invariata) e fai leggere a `guscio/misura.slint` gli stessi token (FE A3, chiude il debito «Task 8 m6»). Togli i token morti `testo-vuoto`, `testo-intestazione`, `testo-ora-grande` e il componente `Vetro`. I letterali che ricadranno sotto i componenti del Task 2 possono restare nella lista delle eccezioni con la nota «Task 2». Le violazioni di colore di Impostazioni restano nella lista con la nota «Task 9».
- [ ] **Step 4: Run** `cargo test --workspace` → PASS, compresi `misure_slint_e_rust` e i test di misura di `moduli/misura.rs` invariati. Foto prima/dopo di Panoramica e Casa a 100 %: identiche.
- [ ] **Step 5: Commit** `refactor(ui): token completi in Tema e recinto delle misure a mano`.

### Task 2: Componenti comuni

**Files:**
- Modify: `crates/assistente/ui/componenti.slint`; cedono i loro componenti `impianti/comandi.slint` (`FiltroComandi`), `guscio/cornice.slint` (`PulsanteTondo`, «… ›»), `guscio/ricerca.slint` (`Tasto`) e `impianti/misure.slint` (interruttore)
- Modify: `guscio/pagina.slint:208-209`, `:256-257`, `impianti/elenco.slint:191-192`, `:211-212`, `:521`, `impianti/elenco_dettaglio.slint:191-192` (togliere le sostituzioni a mano)
- Test: `crates/assistente/src/test_ui.rs`

**Interfaces:**
- Consumes: i token del Task 1.
- Produces, in `componenti.slint`:
  - `Pulsante` coi default `pulsante-alto` / `pulsante-raggio` / `peso-pulsante` e la proprietà `in property <bool> grande` (40 / r 12);
  - `Interruttore` 40 × 20 (modello `misure.slint:161`, spento col filo `bordo-ctl`, pomello 12, tastiera e ruolo `switch` facoltativi);
  - `CampoTesto`: alto 40, `raggio-l`, bordo `sul-pixel(1.5px)` in `bordo-ctl`; in errore `sul-pixel(2px)` in `errore`; testo 15; segnaposto `segnaposto`; etichetta a sinistra facoltativa;
  - `Cursore { flick, alto-contenuto }`: 3 px, `cursore-scorrimento`, raggio 1,5, minimo 16;
  - `Filtro`: 32, `raggio-m`, icona 16 facoltativa; scelto `g3` / 700, altri `testo-2` / 500;
  - `PulsanteIcona` 32 a cerchio, tastiera facoltativa;
  - `Tasto`: mono 11, alto 20, `raggio-xs`;
  - `PulsanteTesto` «… ›»: alto 32 a capsula (r 16), testo 13 `testo-2`;
  - `Anello` con `in property <bool> dentro` (distanza = −spessore), `fuori` (2 px) e `stretto` (1 px), al posto di ogni `distanza:` numerica.
- **Non cambia**: `voce.slint` e `permesso.slint` passano già la loro `altezza`; ereditano solo il peso 700.

- [ ] **Step 1: Write the failing tests**:
  - `pulsante_default_32_r9_700`: un `Pulsante` senza proprietà ha altezza 32, raggio 9 e peso 700;
  - `anello_dentro_sul_bordo_a_175`: a scala 1,75 la distanza dell'anello `dentro` è uguale a −`sul-pixel(2px)`;
  - `nessuna_distanza_anello_numerica`: nessun `distanza:` numerico resta nei `.slint`;
  - `testi_lunghi_non_sforano_a_700`: «Aggiorna il collegamento» dentro un `Pulsante` largo quanto oggi sta nella sua larghezza misurata, a 100 % e a 175 %.
- [ ] **Step 2: Run** `cargo test -p assistente pulsante_default anello_dentro nessuna_distanza testi_lunghi` → FAIL.
- [ ] **Step 3: Implement** i componenti sopra e sostituisci le copie nei file che li cedono. Le 4 barrette di scorrimento diventano `Cursore`; i due «N in attesa ›» / «N avvisi ›» di `cornice.slint:147-188` e `panoramica.slint:117-157` diventano `PulsanteTesto`; le righe di Coda, Agenti e ricerca diventano 40 / `raggio-riga` con un'unica regola: hover `g1`, scelta `g2` più bordo `riga-scelta-bordo`, fuoco `Anello dentro` (FE M3). Il menu resta 32 / `raggio-s`.
- [ ] **Step 4: Run** `cargo test --workspace` → PASS, **compresi senza modifiche** `doppio_clic_sul_bordo_della_riga_non_decide`, `doppio_clic_sulla_voce_non_risponde`, tutti i test dei permessi e `pulsanti_tagliati`. Foto a 100/175 % di Coda, Agenti, ricerca e Casa.
- [ ] **Step 5: Commit** `feat(ui): componenti comuni (pulsante 32/9/700, interruttore, campo, cursore, filtro, anello)`.

### Task 3: Coda e colori di stato

**Files:**
- Modify: `crates/assistente/ui/impianti/elenco.slint`, `crates/assistente/ui/guscio/voce.slint` (solo resa, non la geometria di Nega/Consenti), `crates/assistente/src/coda.rs` (titoli e verbi), `crates/assistente/ui/pannello.slint` (fuoco della Coda)
- Test: `crates/assistente/src/coda.rs` (test di modulo), `crates/assistente/src/test_ui.rs`

**Interfaces:**
- Consumes: `Pulsante`, `Anello dentro`, i token del Task 1.
- Produces: `coda::VERBO_TOGLI = "Archivia"`, usato da tutte le voci non permesso.

- [ ] **Step 1: Write the failing tests**:
  - `quando_vuoi_e_neutro`: l'intestazione, il trattino e il segno del livello informazione usano `testo-tenue`, non `petalo-3`;
  - `un_bianco_per_vista_nella_coda`: con 3 voci informative e una che aspetta, solo l'azione della voce più urgente è primaria; «Archivia» e «Apri il terminale» delle voci informative e fatte sono secondari;
  - `un_verbo_solo_per_togliere`: nessuna voce ha «Ho capito»; tutte hanno «Archivia»;
  - `claude_ha_finito_segno_fatto_icona_agenti`: la voce «fatto» di Agenti ha il segno ^ ^ nel colore di fatto e l'icona `>_`;
  - `titolo_voce_dentro_il_limite`: il titolo di «collegamento con Claude Code da aggiornare» sta nella misura senza ellissi a 100 % («Claude Code: collegamento da aggiornare»), e il motivo va nella seconda riga;
  - `voce_permesso_dice_chi`: il titolo è «<sessione> vuole eseguire un comando» e il comando sta sotto, in mono;
  - `riquadro_terminale_alla_misura`: con un comando di una riga il riquadro è alto quanto il contenuto, la cartella sta subito sotto e «Ctrl Invio consente» sta sulla riga dei pulsanti. Le `x`/`y` di «Nega» e «Consenti» restano uguali a prima (asserzione con le coordinate correnti);
  - `fuoco_segue_la_voce_non_l_indice` (§13.1, rimandato F5 Task 5 m2): se una voce sopra quella col fuoco sparisce, il fuoco resta sulla stessa voce.
- [ ] **Step 2: Run** → FAIL.
- [ ] **Step 3: Implement**. Per il segno di fatto vedi §5.8. Il fuoco per voce usa l'id della voce, non l'indice di riga.
- [ ] **Step 4: Run** `cargo test --workspace` → PASS; i test dei permessi della Coda girano **senza modifiche**. Foto della Coda: Tutte, un livello, gruppo aperto, con permesso.
- [ ] **Step 5: Commit** `fix(coda): informazione neutra, un bianco per vista, verbo unico, fatto di Agenti`.

### Task 4: Pillola

**Files:**
- Modify: `crates/assistente/ui/pillola.slint` (testi, puntino, segno di Non disturbare; non la geometria né i pulsanti), `crates/assistente/src/pillola.rs` (divisione del testo del bloccante), `crates/assistente/src/lati.rs` (formato %)
- Test: `crates/assistente/src/pillola.rs`, `crates/assistente/src/test_ui.rs`

**Interfaces:**
- Consumes: la forma di «Non disturbare» scelta da Paolo nella tavola (voce 11), scritta nel registro.
- Produces: `pillola::dividi_testo_bloccante(nome: &str, comando: &str, largo: f32) -> (String, String, bool)`, che restituisce nome, comando e `taglia_comando`. `taglia_comando == true` è l'unica condizione per «Apri».

- [ ] **Step 1: Write the failing tests**:
  - `nome_ha_un_minimo_garantito`: con «progetto-alfa» e «npm test -- checkout --watch=false» a 100 % il nome non va sotto 88 px (ellissi solo oltre) e il comando intero ci sta, quindi `taglia_comando == false` e il pulsante è «Consenti»;
  - `apri_solo_se_il_comando_non_ci_sta`: un comando di 80 caratteri dà `taglia_comando == true` e «Apri»;
  - `nega_e_secondo_stesso_peso`: «Nega» e «Consenti»/«Apri» hanno lo stesso peso;
  - `geometria_bloccante_ferma`: 540 × 40 e posizioni dei pulsanti invariate (coordinate correnti);
  - `non_disturbare_si_vede`: con Non disturbare acceso la pillola a riposo mostra il segno scelto e il nome per Narrator contiene «Non disturbare»;
  - `puntino_pieno_accanto_agli_occhi` (G A19): il puntino dell'informazione è pieno e sta accanto agli occhi, non sotto;
  - `fatto_dice_in` (UX A23): «progetto-a ha finito in 3:12»;
  - `percento_con_spazio_stretto`: i lati scrivono «80 %» con lo spazio stretto U+202F, come il pannello, se la larghezza ferma dei lati lo regge (altrimenti il test documenta l'eccezione).
- [ ] **Step 2: Run** → FAIL.
- [ ] **Step 3: Implement** con la divisione: prima il minimo del nome, poi il resto al comando; la regola «testo tagliato → Apri» si applica solo al comando (decisione di Paolo, 05/12).
- [ ] **Step 4: Run** `cargo test --workspace` → PASS, test dei permessi **senza modifiche**. Foto della pillola: bloccante (corto, lungo, +N), riposo con Non disturbare, puntino, fatto.
- [ ] **Step 5: Commit** `fix(pillola): nome della sessione prima del comando, Non disturbare visibile, puntino`.

### Task 5: Cornice, riga alta, menu e movimento

**Files:**
- Modify: `crates/assistente/ui/guscio/cornice.slint`, `crates/assistente/ui/pannello.slint` (apertura, `Fuochi.pronti`), `crates/assistente/ui/guscio/menu.slint`, `crates/assistente/ui/carta.slint` (capsula)
- Test: `crates/assistente/src/test_ui.rs`

**Interfaces:**
- Consumes: `Moto`, `PulsanteTesto`; la capsula scelta da Paolo nella tavola (voce 12).
- Produces: `riga-alta` con data e meteo in ogni vista; la proprietà `occhi-tono` della riga alta, che segue il tono più alto (come la pillola).

- [ ] **Step 1: Write the failing tests**:
  - `riga_alta_data_e_meteo_in_ogni_vista`: in Agenti, Casa, PC, Collegamenti, HIRIS e Coda la riga alta mostra la data mono maiuscola e il meteo con l'icona, come in Panoramica;
  - `occhi_riga_alta_col_tono`: con 3 agenti al lavoro gli occhi della riga alta prendono il colore «al lavoro»; con un'attesa, quello di «ti aspetta»; a riposo restano bianchi;
  - `capsula_non_disturbare_nella_riga_alta`: con Non disturbare acceso c'è la capsula «Non disturbare ×»; un clic o Invio lo spegne;
  - `apertura_420_fuoco_su_nega`: col pannello aperto a 420 ms e un permesso presente il fuoco iniziale arriva su «Nega» (`Fuochi.pronti` scatta dopo l'apertura: 420 ms più il margine attuale di 20 ms);
  - `apertura_ridotta_istantanea`: col movimento ridotto l'apertura è istantanea e il fuoco arriva come oggi;
  - `menu_colonna_spunta_comune` (G A20, UX A24): tutte le voci del menu «⋯» hanno la stessa x del testo;
  - `capsula_sopra_il_minimo` (FE A6): il testo della capsula è ≥ 12 px e «AGENTI» con «Al lavoro» sta nei 154 px.
- [ ] **Step 2: Run** → FAIL.
- [ ] **Step 3: Implement**:
  - apertura 420 ms con curva `molla`, chiusura 340 ms `ease-out`, ingresso del corpo di 26 px in `Moto.pagina`;
  - **niente** pressione 0,96 (il grafico la scarta); il menu a scala 0,6 → 1 in 220 ms;
  - divisore della barra: resta `g4`, il grafico lo trova leggibile (FE B5);
  - puntino in più dopo l'icona Collegamenti nella barra di PC (G A27): se è un posto vuoto disegnato, toglierlo;
  - `SchedaBarra` (FE B6): col movimento ridotto il nome compare senza dissolvenza.
- [ ] **Step 4: Run** `cargo test --workspace` → PASS, test dei permessi **senza modifiche**. Foto della riga alta in ogni vista, del menu e di un'apertura a metà.
- [ ] **Step 5: Commit** `fix(cornice): riga alta ferma con data e meteo, occhi col tono, apertura 420 ms`.

### Task 6: Casa

**Files:**
- Modify: `crates/assistente/ui/impianti/comandi.slint`, `crates/assistente/ui/guscio/tieni.slint`, `crates/assistente/src/moduli/pagina_casa.rs`, `crates/assistente/src/moduli/casa.rs` (testi, stati, icone), `crates/assistente/src/ponte/con_moduli.rs` (esito della pressione)
- Test: test di modulo in `pagina_casa.rs` e `casa.rs`, `crates/assistente/src/test_ui.rs`

**Interfaces:**
- Consumes: `delicata::Esito {Rifiutata, SenzaEsecutore, Eseguita}`, già restituito da `Ponte::tieni_completato`.
- Produces: `CardUi.esito: string` («Chiusura inviata» / «Non partito, riprova»), mostrato per 3 s e poi tolto da un `Timer` singolo, non ripetuto.

- [ ] **Step 1: Write the failing tests**:
  - `delicata_dice_tieni_premuto`: col passaggio o col fuoco la seconda riga della card delicata diventa «Tieni premuto: Chiudi»; un clic breve mostra per 2 s «Tieni premuto 4 s per chiudere»;
  - `delicata_conta_i_secondi`: durante la pressione si vedono i secondi che restano (4, 3, 2, 1), aggiornati una volta al secondo e solo durante la pressione;
  - `delicata_dice_l_esito`: `Eseguita` → «Chiusura inviata»; `Rifiutata` o `SenzaEsecutore` → «Non partito, riprova»; l'esito sparisce dopo 3 s; nessun timer resta acceso dopo;
  - `sintesi_segue_il_filtro`: nel filtro Preferiti con 1 luce accesa su 6 la testata dice «Preferiti · 1 accesa su 6»;
  - `spegni_dice_l_ambito`: «Spegni le 3 luci» per tutta la casa, «Spegni la stanza» per una stanza;
  - `stati_concordati`: «Aperto/Chiuso» per cancelli e garage, «Bloccata/Sbloccata» per le serrature;
  - `icona_per_tipo`: cancello, garage, serratura e presa hanno icone distinte e diverse dalla casetta del modulo;
  - `non_disponibile_attenuata`: una card non disponibile è attenuata, senza ruolo di interruttore attivo, e Narrator dice «non disponibile»;
  - `fuori_servizio_con_eta`: Casa scollegata da 6 minuti dice «Casa non raggiungibile da 6 min», non ripete «nessun dato», e offre «Riprova» (che mostra «Provo…» e poi l'esito) e «Impostazioni della casa»;
  - `tab_entra_nella_pagina` (UX A6): aperta Casa dalla barra, il primo Tab va al filtro scelto, poi alle card; il filtro che scorre porta in vista l'elemento col fuoco;
  - `nome_sola_lettura_intero_per_narrator`: il nome tagliato nella vista resta intero nel nome per Narrator.
- [ ] **Step 2: Run** → FAIL.
- [ ] **Step 3: Implement**. La lista che scorre sfuma in fondo come la Coda (G A23). La card accesa resta com'è fino alla scelta di Paolo (tavola, voce 5), che entra nel Task 11.
- [ ] **Step 4: Run** `cargo test --workspace` → PASS, compresi i test delicati di F5 **invariati** (garage, serratura, Spazio, nessun verbo opposto). Foto: Casa a riposo, Preferiti, Ingresso, tieni premuto a metà, esito, scollegata.
- [ ] **Step 5: Commit** `fix(casa): tieni premuto parlante con esito, sintesi del filtro, stati e icone per tipo`.

### Task 7: Panoramica, Agenti, PC e Collegamenti

**Files:**
- Modify: `crates/assistente/ui/guscio/panoramica.slint`, `crates/assistente/src/moduli/{casa,agenti,pc,collegamenti}.rs` (frasi delle carte), `crates/assistente/src/moduli/pagina_agenti.rs`, `crates/assistente/src/moduli/pagina_pc.rs`, `crates/assistente/ui/impianti/misure.slint`, `crates/assistente/ui/impianti/elenco_dettaglio.slint`
- Test: test di modulo e `crates/assistente/src/test_ui.rs`

**Interfaces:**
- Consumes: la parola per i collegamenti scelta da Paolo nella tavola (voce 10), scritta nel registro.

- [ ] **Step 1: Write the failing tests**:
  - `carta_casa_luci_accese`: «4 luci accese» oppure «Tutto spento», mai «3 luci»;
  - `collegamenti_un_nome_solo`: carta, scheda, pagina ed etichetta usano la stessa parola (quella scelta), con il nome breve della scheda derivato da quella;
  - `carta_agenti_limite_col_nome`: «Claude 5 ore: 5 %» (il limite più alto col suo nome);
  - `orologio_icone_d_azione_distinte`: «Collega Claude» ha la spina, «Aggiungine uno» il «+»;
  - `chiave_admin_fuori_dalla_testata`: senza Claude collegato l'avviso non c'è; con Claude collegato diventa il collegamento breve «Spesa: aggiungi la chiave ›», che apre Impostazioni › Agenti;
  - `apri_l_ultimo_terminale`: il pulsante si chiama «Apri l'ultimo terminale» e la nota sotto sparisce;
  - `dettaglio_durata_chiara`: «In corso da 0:20»;
  - `carta_misura_pc_anatomia`: valore mono 28 con l'unità, barra sottile, dettaglio sotto (12, `testo-tenue`), non accanto al valore;
  - `pc_parole_chiare`: «Carica completa» / «In carica»; «Impostazioni di Windows»; «Muto» resta solo come pulsante della barra;
  - `sintesi_col_sotto_testo` (G A21): «Tutto regolare» del PC e la sintesi di Casa hanno la riga tenue «aggiornato ora» / «aggiornato 2 s fa», scritta solo quando cambia il testo (niente ridisegno al secondo a riposo: oltre il minuto «aggiornato alle 09:12»).
- [ ] **Step 2: Run** → FAIL.
- [ ] **Step 3: Implement**. Le carte da configurare restano come sono (la proposta «più tenui» è della tavola).
- [ ] **Step 4: Run** `cargo test --workspace` → PASS. Foto: Panoramica (griglia e Orologio), Agenti (elenco e dettaglio), PC e Collegamenti.
- [ ] **Step 5: Commit** `fix(pagine): frasi delle carte, Agenti senza avviso fisso, PC più chiaro`.

### Task 8: Ricerca

**Files:**
- Modify: `crates/assistente/ui/guscio/ricerca.slint`, `crates/assistente/src/ponte/con_ricerca.rs`, `crates/assistente/src/ricerca.rs` (valore a destra)
- Test: `crates/assistente/src/ricerca.rs`, `crates/assistente/src/test_ui.rs`

**Interfaces:**
- Consumes: `CampoTesto`, `Tasto`, `EtichettaMono`, la regola delle righe del Task 2.
- Produces: `RisultatoUi.valore: string` (es. «Accesa», «21,5°», «al lavoro»). È solo lettura: D1 resta, nessun comando dalla ricerca.

- [ ] **Step 1: Write the failing tests**:
  - `velo_pieno`: il fondo del velo è opaco, la pagina sotto non si legge (alfa 1,0 del colore di fondo, al posto dell'82 %);
  - `hiris_senza_bagliore`: nessuna luce dietro la riga «Chiedi a HIRIS»; la riga scelta ha la stessa resa delle altre (fondo `g2` più bordo);
  - `nessun_risultato_dice_la_frase`: con «zzqx» l'etichetta «RISULTATI» è nascosta e compare «Nessun risultato per «zzqx»», con la riga HIRIS come azione;
  - `risultati_col_valore`: la luce accesa mostra «Accesa» a destra e il contesto «Casa, Cucina»;
  - `hiris_presto_finche_non_c_e`: finché HIRIS non è disponibile la riga dice «Chiedi a HIRIS · presto» in tono tenue e Ctrl+Invio non fa nulla;
  - `etichetta_risultati_e_etichettamono`: «RISULTATI» usa `EtichettaMono` con `traccia-etichetta`.
- [ ] **Step 2: Run** → FAIL.
- [ ] **Step 3: Implement**. Il velo pieno sostituisce il vincolo «velo 82 %» del piano F5 (correzione di Paolo, giro grafico).
- [ ] **Step 4: Run** `cargo test --workspace` → PASS, test di F5 su D1 e sulla guardia di 600 ms **invariati**. Foto: vuota, risultati, nessun risultato, HIRIS scelta.
- [ ] **Step 5: Commit** `fix(ricerca): velo pieno, HIRIS senza bagliore, frase senza risultati, valore a destra`.

### Task 9: Impostazioni

**Files:**
- Modify: `crates/assistente/ui/impostazioni.slint`, `crates/assistente/src/finestra_impostazioni.rs` (titolo e barra scura)
- Test: `crates/assistente/src/test_ui.rs`

**Interfaces:**
- Consumes: `Filtro`, `CampoTesto`, `Interruttore`, `PulsanteIcona`, `Cursore`, `Tema.filo-1`, `EtichettaMono`.

- [ ] **Step 1: Write the failing tests**:
  - `errori_in_rosa`: i 13 punti di FE A2 (`:208`, `:1253`, `:1332`, `:1469`, `:2030`, `:2067`, `:2097`, `:2386`, `:2498`, `:2676`, `:2730`, `:2751`, `:2807`) usano `Tema.errore`; il pallino di `Stato` usa `fatto`, `aspetta` ed `errore`. Il test del Task 1 non ha più eccezioni «Task 9»;
  - `rosa_leggibile`: `contrasti_dei_token` passa col rosa su `g1` al corpo 13 (≥ 4,5);
  - `sezioni_sono_filtri`: le sezioni usano `Filtro` con l'icona, ruolo `tab`, e la logica del fuoco resta invariata;
  - `fuoco_sulla_sezione_scelta` (UX A7): entrando nella colonna il fuoco va sulla sezione scelta e la segue;
  - `sezione_si_chiama_agenti`: «Agenti», non «Claude»;
  - `campi_40_bordo_netto`: i campi sono `CampoTesto` 40 col bordo `sul-pixel(1.5px)`;
  - `parole_neutre`: «Le sessioni compaiono nella pillola, coi permessi da decidere» (UX A21); «Preferiti · 7»; «Mostra l'icona nell'area di notifica»; «Da aggiornare» con la riga del motivo (UX A27, A30);
  - `stelle_bianche`: le stelle dei preferiti sono bianche piene, non gialle;
  - `titolo_isola_e_barra_scura`: la finestra si chiama «isola — Impostazioni» e chiede la barra del titolo scura (`DwmSetWindowAttribute` con `DWMWA_USE_IMMERSIVE_DARK_MODE = 20`, solo su Windows).
- [ ] **Step 2: Run** → FAIL.
- [ ] **Step 3: Implement**:
  - sostituisci `Sezione`, `Campo`, l'interruttore 44×24, `BottoneIcona` 28 e la barretta 4 px coi componenti comuni;
  - ogni `border-width: 1px` diventa `Tema.filo-1`;
  - `Etichetta` diventa `EtichettaMono` col colore `testo-tenue`.
- [ ] **Step 4: Run** `cargo test --workspace` → PASS. Foto: tutte e 7 le sezioni, a 100 e 175 %.
- [ ] **Step 5: Commit** `fix(impostazioni): colori di stato, componenti comuni, nomi e barra di isola`.

### Task 10: Gestione

**Files:**
- Modify: `crates/gestione/ui/schede.slint`, `crates/gestione/ui/cornice.slint`
- Test: test UI del crate `gestione`

**Interfaces:**
- Consumes: il token e i componenti del Task 1 e del Task 2. Gestione importa già `tema.slint`: verifica che importi anche `componenti.slint`; se non lo importa, il task lo aggiunge.

- [ ] **Step 1: Write the failing tests**:
  - `linguette_32`: le linguette sono alte 32, col `raggio-m` e i colori del filtro (scelta `g3`/700, le altre `testo-2`/500, non `testo-tenue`);
  - `righe_32`: `alto-riga` 32 e la testata ≥ 32; la riga portata in vista resta giusta;
  - `marchio_senza_petali`: nell'intestazione occhi piccoli fermi (scala 0,8, `attivo: false`), nessun gradiente di petali;
  - `pulsanti_nuovi_in_gestione`: i pulsanti sono 32/9/700.
- [ ] **Step 2: Run** → FAIL.
- [ ] **Step 3: Implement**. La logica di tastiera delle linguette (←/→/Home/Fine) resta com'è. La barra di scorrimento chiara del contenuto esterno (pagina web) è fuori dal nostro disegno: la si lascia, e la cosa si scrive nel rapporto.
- [ ] **Step 4: Run** `cargo test --workspace` → PASS. Foto di Gestione a 175 % (la finestra segue i DPI di Windows).
- [ ] **Step 5: Commit** `fix(gestione): linguette e righe 32, pulsanti nuovi, marchio con gli occhi`.

### Task 11: Scelte della tavola, pulizia, misure e documenti

**Files:**
- Modify: secondo le scelte di Paolo scritte nel registro (voci 1-9 della tavola che lui approva, più la 5 card accesa); `crates/assistente/ui/tema.slint` (alias dei grigi); `CHANGELOG.md`; spec §5.2 e §8; `docs/superpowers/plans/2026-11-20-assistente-ridisegno-f1-rimandati.md`
- Test: secondo le scelte, più quelli sotto

**Interfaces:**
- Consumes: tutti i task precedenti.

- [ ] **Step 1: Write the failing tests**:
  - per ogni proposta approvata da Paolo, un test con le sue asserzioni, scritte dal coordinatore nel registro quando arriva la risposta alla tavola;
  - `un_nome_per_grigio`: dopo la rinomina gli alias `scheda-sopra`, `scheda-attiva`, `vetro-bordo`, `card-fondo`, `riquadro-fondo` e `neutro-*` non sono più usati fuori da `tema.slint` (FE B1);
  - `sovrapposizioni_raggio_menu`: il menu «⋯», il popup di `Scelta` e le sovrapposizioni di Impostazioni usano `raggio-menu` (FE B7).
- [ ] **Step 2: Run** → FAIL.
- [ ] **Step 3: Implement**.
- [ ] **Step 4: Verify**:
  - `cargo test --workspace` e clippy verdi;
  - `tools/misura.ps1` a riposo (`--umore calm`, corse alternate contro l'exe di 782df6a): RAM +0,2 MB al massimo, CPU ≤ 0,05 %;
  - nessun ridisegno a riposo;
  - foto finali di tutta isola a 100/175 % in `.superpowers/ux/giro-grafico/foto-dopo/`, con gli stessi nomi di `foto/` dove esistono.
- [ ] **Step 5: Docs e commit**:
  - CHANGELOG «Giro grafico»;
  - spec §5.2 coi valori nuovi (velo pieno, Moto, un bianco per vista);
  - rimandati «Dopo il giro grafico», con le voci non fatte e il loro perché. Fra queste, già decise:
    - FE B4: Collegamenti copia della Casa, che è un rifacimento e non una correzione visiva;
    - FE B8: testata di pagina in Impostazioni, che UI/UX non chiede;
    - barra di scorrimento del contenuto web di Gestione;
    - pulsanti della pillola 30 / r 8;
  - commit `docs: chiusura del giro grafico`.
