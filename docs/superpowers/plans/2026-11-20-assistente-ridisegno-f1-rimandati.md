# Ridisegno F1 — punti rimandati, debiti e prove dal vivo

Raccolti dal registro di lavoro della fetta F1 (23/11/2026) prima di cancellarlo. Da leggere nel piano di F2 e successivi.

## Decisioni del coordinatore

- Ruling: «Consenti» resta neutro come «Nega» (regola M3), non bianco primario come nelle bozze — Paolo ha detto «procedi» senza scegliere, applicata la raccomandazione prudente — costo: un ritocco di stile se Paolo lo vuole bianco.
- Ruling C1: Consenti neutro ovunque (togliere riga 24 del piano; RegolaPulsanti.tipo invariata; test rinominati *_nega_e_consenti_sono_neutri, puntati sui nuovi file dopo che attesa.slint sparisce) — regola M3 — costo: nessuno.
- Ruling C2: testi delle scale accorciati come in preflight.md («Collega Claude», «7 giorni 61 %», «A riposo», «Scollegata», «{n} luci», «{n} link», «Nessun link»; temperature: l'implementatore sceglie un testo che sta nei limiti, provato dal test) — i limiti in pixel sono vincolanti (§13.7) — costo: parole da ritoccare in F2–F3.
- Ruling C3: cfg_attr(not(test), allow(dead_code)) sul modulo moduli dal Task 2 al Task 4; eliminati OraGrande, Registro::config(), fissati, Fonte::nome(); Capsula solo #[cfg(test)]; campi di FuoriMisura stampati esplicitamente — clippy -D warnings — costo: nessuno.
- Ruling C4: il Task 3 dichiara il cambio d'ordine (Agenti primo) in CHANGELOG e aggiorna gli indici del test del dock.
- Ruling C5: regola unica per i token non elencati (neutro→g3/g4, azione→primario, pericolo→errore, vetri→g1/g2/filo); «? 500 : 400» → «? 700 : 500»; il test iniziali_dei_collegamenti si aggiorna, non si perde.
- Ruling C6: Occhietti nasce nel Task 6 in ui/guscio/occhietti.slint, riusato in 7 e 8.
- Ruling C7: tracking mono .07em.
- Ruling C8: «›» disegnato come Path, omesso nel nome per Narrator (§13.10).
- Ruling C9: i file mancanti elencati in preflight.md fanno parte dei rispettivi task (controllare anche pc_stats.rs).
- Ruling C10: tolto il parametro inutile di fascia().
- Ruling C11: «N in attesa ›» e fascia nell'ordine di Tab dopo la voce e prima di carte/tessere (§5.9).
- Ruling C12: fatto non visto = petalo-3 blu; gestione_protocollo::testo_pulito; moduli_aggiorna("pc") alimentato dal punto dove arrivano gli StatPc; camelCase ultimoLancio; ConfigModulo.id con serde(default); la scheda della barra mostra nome_breve; Task 7 sette casi; impostazioni_a_finestra_minima va creato; la rotella sul pulsante volume rispetta l'impostazione volume_rotella esistente.
- Ruling: Task 4 I1 — la riga per la sessione ferma in attesa di un tuo messaggio (non un permesso) ha titolo «Tocca a te» con tono Guarda, non «Ti aspetta» (parola riservata al tono Aspetta del permesso bloccante) — vocabolario chiuso della spec — costo: una parola da ritoccare se Paolo preferisce altro.
- Ruling: Task 6 — la luce che si accende in 1,2 s all'apertura del pannello con un tono acceso resta — l'apertura è una transizione ammessa dai vincoli, nessun costo a riposo — costo: nessuno.
- Ruling: Task 7 C1 — si corregge ORA nel Task 7, non si rimanda (sicurezza M3, spec 17/11 r.97 e dec. 11): il permesso nella Coda si apre col titolo a capo e il dettaglio intero scorrevole (comando in JetBrains Mono NL, sessione visibile), «Consenti» raggiungibile solo dopo aver visto il fondo del testo come in M3; test sostitutivo di titolo_della_voce_espansa_va_a_capo. Il brief chiedeva titolo in ellissi: prevale il vincolo «Sicurezza di Claude invariata» — costo: un po' di lavoro in più nel Task 7, la Panoramica (Task 8) riusa lo stesso dettaglio.
- Ruling: il ritorno dopo la chiusura sopra +2 MB è in gran parte preesistente; si accetta per F1 a condizione che la revisione finale verifichi che non cresca con aperture ripetute (nessuna perdita) — costo se sbagliato: memoria che sale nel tempo.
- Ruling: n1 (fuoco perso se la voce A è sostituita da una B con solo pulsante delicato) e n2 (testo sopra «Apri» nel caso m3) parcheggiati, da correggere all'inizio di F2 prima che qualunque modulo produca voci con un solo pulsante delicato — oggi il caso non è raggiungibile, nessuna seconda ondata ammessa — costo se sbagliato: tastiera persa fino a Tab in un caso oggi impossibile.

## Rimandati, debiti, prove dal vivo

- Task 1: minor (deferred): commento in tab_porta_in_vista_la_soglia_di_spesa su «non trovata = sotto il bordo».
- Task 1: minor (deferred → Task 10): sovrapposizioni g1 su righe g1 (SceltaIcona, ConfermaElimina, popup Scelta) staccate solo dal filo ≈1,2:1.
- Task 1: minor (deferred → Task 10): traccia g4 ≈1,5:1, archi/barre vuote più deboli.
- Task 1: minor (deferred): primario-sopra non nel test dei contrasti; colore_del_token senza limite su alias ciclici.
- Task 1: minor (deferred → Task 10): suggerimento g2 sulla riga Claude in hover g2, staccato solo dal filo; menu-fondo alias di suggerimento.
- Task 2: minor (deferred → carry to Task 6/8 briefs): nome di carta/scheda NON con il componente Etichetta (12 px) ma con token di corpo/tracking da Tema condivisi con MisuraTesto (o componente EtichettaCarta); geometria_schede misura con Stile::Etichetta.
- Task 2: minor (deferred): MARGINE 3 px largo per il mono; «…» non nei testi del confronto; accorcia con massimo < «…»; avviso unused notify-rust preesistente.
- Task 3: minor (deferred → Task 4): test da capo a fondo assistente.json con «claude» → collega → dock (oggi &c.moduli→&[] resterebbe verde); verificare che livelli_voci sia collegato in attese_cambiate; «—» nel nome Narrator; tono calcolato due volte in moduli_nel_pannello.
- Task 3: DEBITO F6: reintrodurre Registro::config() col test «scrive agenti» e portare su agenti il «fissato» di una voce claude; moduli di tipo sbagliato → config di default (rivedere quando moduli si scrive).
- Task 3: minor (deferred): CHANGELOG «non fa più» → «non fa».
- Task 4: minor (deferred): frase_breve confronta stringhe (meglio frase_errore_breve); sensore di dentro senza virgola decimale; dopo «Spegni tutte» il bottone resta fino alla conferma HA; Tono::luce solo test non legato a Tema.luce-tono; asserzione di da_chiuso_non_si_ricalcola che non può fallire.
- Task 4: minor (deferred → final review / F2): claude.rs:384 dice ancora «Ti aspetta» per la riga della vista Agenti con livello Attenzione (tono Guarda) — stesso doppio uso della parola.
- Task 5: minor (deferred): assert !.tmp.exists() non può fallire; collegamenti.aggiungi senza test; ora del lancio da con_claude::adesso_unix (accoppiamento).
- Task 6: minor (deferred): k1/k2 della luce cambiano di colpo fra «ti aspetta» e gli altri toni; foto task-6-foto da cancellare alla chiusura.
- Task 6: minor (deferred → final review): pillola «Volume 40%» senza spazio, diverso da barra/PC «Volume 40 %».
- Task 7: REQUISITO per Task 8 (da rereview-2 n1): la voce della Panoramica che apre un permesso non deve far nascere «Nega» sotto il punto del clic (doppio clic sulla 2ª carta nega senza volerlo), oppure deve ignorare il secondo clic; test.
- Task 7: minor (deferred): nessun test isola il riarmo al fondo di un testo lungo; doppio_clic_su_apri_non_consente prova solo la posizione; minor m1–m3 di task-7-rereview-1.md; testo dell'avviso di prova (attenzione.rs:485) parla ancora di «voce espansa»; un permesso aperto che cambia posto si richiude (sicuro, ma si deve riaprire).
- Task 7: da provare dal vivo (Task 11): entrare nella Coda e cliccare «Consenti» entro 600 ms è ignorato; permesso lungo: Consenti solo dopo il fondo.
- Task 8: minor (deferred → final review): m1 «+N» a 2 px dal «Nega» della riga 0 della Coda; m2 guardia 600 ms sul dal condiviso, Nega ignorato senza segno; m3 indice-nega su un pulsante delicato fragile; m4 `intera` non considera il titolo in ellissi; m6 legame Stile::Etichetta↔Tema.etichetta-* solo commento.
- Task 8: REQUISITO per Task 10: centro-a a tutto il corpo (224) per tutte le viste.
- Task 8: da dire a Paolo: dalla Panoramica un permesso vero mostra sempre «Apri», mai «Consenti» (scelta prudente).
- Task 8: da provare dal vivo (Task 11): Narrator con UIA vera sulle carte; doppio clic reale su «Nega» con due permessi; luce della carta a 125/150 %.
- Task 9: minor (deferred): test doppio clic «{n} avvisi ›»→Coda; «solo se cambia» confronta stringhe e manca il test «non riscrive»; nessun test sulla scala 0,96; animazioni a vuoto uscendo dalla Panoramica.
- Task 9: da provare dal vivo (Task 11) / mostrare a Paolo: Narrator su fascia e avvisi; scala 0,96 a 125/150/175 %; 32 px vuoti fra voce e tessere nell'Orologio.
- Task 10: minor (deferred → F2 vista Agenti): righe «Errore» della vista Agenti in blu (livello Attenzione) mentre la carta le mostra rosa come errore — parola/tono discordanti (preesistente).
- Task 10: minor (deferred): pc.slint:1143 to-uppercase() senza accessible-label; foto Agenti con riga «Ti aspetta» finta; foto Impostazioni «100 %» identiche a 175 %; ramo «testo accorciato» di pulsanti_tagliati mai visto fallire; linter del maiuscolo largo.
- Task 10: da vedere dal vivo (Task 11): sovrapposizioni aperte, anello del fuoco (filo nero dentro i Flickable, 1 px in più) a 125/150 %.
- Ruling: n1 (fuoco perso se la voce A è sostituita da una B con solo pulsante delicato) e n2 (testo sopra «Apri» nel caso m3) parcheggiati, da correggere all'inizio di F2 prima che qualunque modulo produca voci con un solo pulsante delicato — oggi il caso non è raggiungibile, nessuna seconda ondata ammessa — costo se sbagliato: tastiera persa fino a Tab in un caso oggi impossibile.

## Triage della revisione finale

Vedi la sezione «Possono aspettare (F2+)» riportata qui sotto.

### Possono aspettare (F2+)

- **Task 1**: commento in `tab_porta_in_vista_la_soglia_di_spesa`; `primario-sopra` fuori dal test dei contrasti; `colore_del_token` su alias ciclici.
- **Task 2**: `MARGINE` 3 px; «…» fuori dal confronto; `accorcia` con massimo < «…»; avviso `notify-rust` preesistente.
- **Task 3**: **DEBITO F6** (`Registro::config()`, `fissato` da `claude` ad `agenti`, voci illeggibili di `moduli` che azzerano la configurazione). Va nel brief di F6. In F1 nessuno scrive `moduli`, quindi non c'è rischio reale.
- **Task 4**: `frase_breve`, virgola del sensore, bottone «Spegni tutte» fino alla conferma di HA, `Tono::luce` solo test, asserzione che non può fallire in `da_chiuso_non_si_ricalcola`.
- **Task 5**: `!.tmp.exists()` che non può fallire; `collegamenti.aggiungi` senza test; `adesso_unix` preso in prestito da `con_claude`.
- **Task 6**: k1/k2 della luce che cambiano di colpo.
- **Task 7**:
  - m1-m3 di `task-7-rereview-1.md`;
  - n3 `doppio_clic_su_apri_non_consente`: il nome promette più di quanto prova, da rinominare;
  - permesso aperto che cambia posto e si richiude (sicuro).
- **Task 8**:
  - m2 / qui m4: «Nega» muto senza segno → F2, con un aspetto inerte;
  - m4 / qui m5: test titolo↔`MASSIMO_STRUMENTO`;
  - m6: legame `Stile::Etichetta`↔`Tema.etichetta-*`.
- **Task 9**: test del doppio clic «{n} avvisi ›», test «non riscrive» della fascia, test della scala 0,96, animazioni a vuoto uscendo (qui m7).
- **Task 10**:
  - `pc.slint:1143` `to-uppercase()` senza `accessible-label`: da sentire con Narrator dal vivo; se lo legge lettera per lettera va corretto prima del merge;
  - «Errore» blu nella vista Agenti → F2;
  - foto di Agenti e delle Impostazioni a 100 %;
  - ramo di `pulsanti_tagliati`;
  - linter del maiuscolo.
- **Già chiusi in anticipo dal Task 10**: «Tocca a te» in `claude.rs`, «Volume 40 %» nella pillola, testo dell'avviso di prova.

### Requisiti e «da provare dal vivo»: stato

- **REQUISITO Task 7 → Task 8** (nessun «Nega» sotto il clic che apre un permesso dalla Panoramica): **soddisfatto**.
  - «Apri», «+N» e la carta portano a un permesso aperto, il cui «Nega» sta in alto (y 46-78), lontano dai pulsanti della voce (in basso a destra).
  - Resta il margine stretto di «+N» verso le righe dell'elenco (m1).
- **REQUISITO Task 8 → Task 10** (`centro-a` = 224): **soddisfatto** (Task 10, `misure_slint_e_rust`).


## Dopo F2 (24/11/2026)

Stato dei punti di F1 e rimandati nuovi della fetta F2 (registro di lavoro `.superpowers/sdd/2026-11-23-assistente-ridisegno-f2/`). La revisione dell'intera fetta (Task 9 Step 4) e la prova dal vivo con Paolo (Step 5) non sono ancora fatte: i punti che le riguardano sono sotto «Da provare dal vivo» e «Per la revisione finale».

### Punti di F1 chiusi in F2

- **n1** (fuoco perso se la voce A è sostituita da una B con solo pulsante delicato) e **n2** (testo sopra «Apri»): chiusi nel Task 1, con le regole anche per `init`, `vai`, `voce-altre`, `in-attesa` e ↑.
- **Task 8 m2 / «Nega» muto senza segno**: chiuso nel Task 4 (aspetto inerte per i 600 ms, componente `Inerzia`).
- **Task 8 m5 / test titolo↔`MASSIMO_STRUMENTO`**: chiuso nel Task 1 (`titolo_della_voce_con_strumento_al_massimo`).
- **«Errore» blu nella vista Agenti** (Task 4 e Task 10 di F1): chiuso nel Task 5, la sessione in errore è rosa.
- **Task 7: permesso aperto che cambia posto si richiude**: chiuso nel Task 3 (la validità la decide l'id).
- **Task 7: testo dell'avviso di prova che parla di «voce espansa»**: chiuso nel Task 8.
- **Task 7: nessun test isola il riarmo al fondo di un testo lungo**: chiuso per la pagina Agenti (`agenti_fondo_del_testo_riarma`, Task 7).
- **Task 8 m1** («+N» a 2 px dal «Nega» della riga 0 della Coda): affrontato nel Task 3 (i pulsanti del permesso nella Coda sono alti 32 e finiscono 4 px sopra le righe, con test sui rettangoli interi).
- **Task 4 / Task 10: vista Claude e `VoceAperta`**: tolte (Task 6 e Task 3), con i loro test rinati sulle superfici nuove.

### Di F1 non portati in F2 (restano aperti per F3+)

- **Task 8 m6**: legame `Stile::Etichetta`↔`Tema.etichetta-*` solo a commento.
- **Task 9 (minor)**: test del doppio clic «{n} avvisi ›»→Coda, test «non riscrive» della fascia, test della scala 0,96, animazioni a vuoto uscendo dalla Panoramica.
- **Task 2 (minor)**: nome di carta/scheda con token di corpo/tracking condivisi con `MisuraTesto` (o componente `EtichettaCarta`).
- **Task 7 m1–m3 di `task-7-rereview-1.md`**: il file è andato perso; la revisione dell'intera fetta ricontrolla la Coda col permesso da capo.

### Nuovi rimandati di F2

- Task 1: percorsi extra (`init`, `vai`, `voce-altre`, `in-attesa`, ↑) senza test con voce a solo pulsante delicato; asserzioni «Invio non concede» che non possono fallire (usare Ctrl+Invio); la regola C20 riarma senza `Permessi.chiede`; fuoco carta 1→0; `solo_delicato` duplica `solo_consenti`; CHANGELOG «Tab va avanti» non provato.
- Task 2: il test di `chiesto` non prova il fuso (passare il fuso a `permesso_ui`); `testo_notifica` dovrebbe leggere la sessione da `v.permesso.sessione`; costruttore condiviso per l'`EventoHook` di permesso nei test.
- Task 3: passo di 24 px nel test del doppio clic per dimezzare il tempo della suite.
- Task 4: la pillola (altra finestra, solo «Consenti» protetto, senza armamenti) non si mostra inerte: oltre F2 (F4).
- Task 6: helper `tasto`/`etichetta_col_fuoco` ripetuti; voce della casa con `creata` nel futuro nel test; nessun test della nota su due righe con titolo lungo; senza chiave la cartella solo nel dettaglio; filo g4; «Collega» primario.
- Task 8: O1, la regola «una volta sola» di `permesso-chiesto` dipende da `vista_claude` falso a ogni apertura: commento o `debug_assert!` in `pannello_aperto`.
- Task 9: misura a riposo del pannello (con la finestra visibile) più alta di 0,02 punti di CPU di F1 a parità di sessione; da riguardare se cresce.

### Esito della revisione finale (24/11/2026)

La revisione è conforme alla spec. Ha trovato un solo Important, I1: nessun test vedeva «Consenti» spostarsi dentro la vista. È chiuso in 590a0b1 con `consenti_a_posto_fisso_col_testo_che_cambia`, ricontrollato su Opus. Nella stessa ondata sono chiusi:
- **m1:** nella riga col permesso si accorcia prima il nome;
- **m5:** il commento della difesa in più.

Le mutazioni P e O e lo slittamento di 26 px sono tutti uccisi.

Rimandati:
- **m2 (preesistente, F1):** la carta Agenti dice «Tocca a te» con la capsula «Aspetta», mentre la pagina dice «1 ti aspetta / Chiede: …». Da allineare in F3, `moduli/agenti.rs:77`.
- **m3:** CPU del pannello fermo +0,02 punti. L'ipotesi è l'albero più grande, cioè i due `Permesso` sempre vivi. Va misurata prima di F3 con una build usa e getta senza i due `Permesso`. Nella stessa occasione va fatta la misura mancante della pillola a riposo, a schermo sbloccato (`f9-frames.ps1 -Scenario riposo`).
  - **Esito (F3, Task 1, 24/11/2026): ipotesi NON confermata.** Con `permesso.slint` svuotato la CPU di `--apri` scende di 0,016 e 0,010 punti rispetto alla stessa exe misurata subito dopo (0,012 e 0,023 rispetto alla media di quattro prove): non di 0,015 in entrambe, e il rumore fra prove della stessa exe (0,077–0,118 %) è più grande dell'effetto. Nessun rimedio in F3 (toccherebbe il permesso); regola per F3: gli impianti nuovi stanno dentro `if vista == …`. Misurata a PC bloccato; ripetibile a schermo sbloccato.
  - **Pillola a riposo a schermo sbloccato: misurata nella chiusura di F3** (il PC era bloccato nel Task 1: 29 fotogrammi per prova nei primi 5 s e nessuno dopo, cioè pillola non disegnata). Sbloccato: solo il battito degli occhi (12 fotogrammi in 195 ms ogni 4,6 s), 8,5 MB e 0,006 % di CPU. Chiuso.
- **Test di m1:**
  - nessun test protegge le righe senza permesso dalla regola nuova (mutazione R2b sopravvissuta);
  - la stima di `misura.rs` (13 px meno 3 px di margine, Inter Medium contro il peso di base) non vede un taglio sotto i 3,6 px.
- **Fuori da F2:** la build dei test stampa l'avviso `unused dependency notify-rust` (cargo 1.100), preesistente da `a8d917f`.

### Per la revisione finale

- Task 3: mutazioni non eseguite D2, E, F, G, H, K, L, N, O, P, R (patch in `scratchpad\mut3p\`, `rerev3b.sh`): provare per prime P (posto invisibile di «Consenti» cliccabile) e O (posto di «Nega» che si sposta). Posizioni durante lo scivolamento di 26 px in 280 ms dalla Panoramica non verificate.
- Task 1/4: doppio riarmo possibile (`consenti-compare` del C20 più `claude_riarma`) quando A→B passa da «Apri» a «Consenti»: il conteggio degli `armamenti` lo tiene presente (innocuo).

### Da provare dal vivo con Paolo (Task 9 Step 5)

Il 24/11/2026 Paolo ha installato la build 2cb8de4, ha provato il permesso dalla pagina Agenti e ha dato l'OK per passare a F3. Le altre prove di questo elenco passano alla prova dal vivo di F3, insieme alla foto della Coda col permesso aperto.

- Claude Code vero con un permesso **negato e uno consentito** dalla pagina Agenti (anche arrivandoci col clic sulla pillola), dalla Coda e dalla voce della Panoramica; nella Coda «Consenti» entro 600 ms ignorato (aspetto inerte visibile) e permesso lungo consentito solo dopo il fondo.
- **Doppio clic reale su «Nega» con due permessi** (Panoramica e Agenti); la voce con un solo pulsante delicato (`--prova-avviso`); nomi delle sessioni = titoli delle schede di Claude Code.
- Tastiera e **Narrator con UI Automation vera** su righe, dettaglio, permesso e carte; anello del fuoco nella colonna che scorre e nel testo del permesso a 125/150 %; pagina Agenti a 100 % e 175 %.
- **Tocco su uno schermo touch vero, penna, touchpad** (clic senza muovere il cursore): un tocco non decide un permesso (regola del movimento, Task 7); Esc nel permesso di Agenti chiude il pannello; il riquadro del comando mostra circa due righe alla volta (un testo lungo chiede molti ↓).
- Fuori da F2, nello stesso giro se Paolo vuole: volume, Griglia/Orologio, fascia e avvisi, scala 0,96, luce della carta a 125/150 %, `pc.slint` `to-uppercase()` con Narrator.

### Da dire a Paolo

- «Apri» della voce nella Panoramica porta ancora alla Coda; è la pillola che porta alla pagina Agenti (la decisione 5 riguarda solo la pillola).
- Subito dopo l'apertura dalla pillola un Invio nega (il fuoco è su «Nega»; nei primi 600 ms lo ferma la guardia).
- Esc nel permesso di Agenti chiude il pannello; col touchscreen un tocco non decide un permesso (usa Ctrl+Invio o il mouse): se Paolo usa il touchscreen va rivisto.
- Scelte del coordinatore da confermare o togliere: «Torna all'elenco» come pulsante per il mouse (costo: un pulsante da togliere); l'etichetta sopra il campo secondo lo strumento («TERMINALE», «FILE», «INDIRIZZO», «RICERCA»); senza chiave da amministratore la nota della spesa in chiaro nella testata.

## Dopo F3 (27/11/2026)

Registro di lavoro `.superpowers/sdd/2026-11-24-assistente-ridisegno-f3/`. Revisione finale chiusa (C1, I1, I2, m1–m4 e gli 8 rimandati col «SÌ» corretti in 1895111 ed e399600); prova dal vivo con Paolo fatta il 27/11 (luci accese gialle in 12a7ca2).

### Rimandati della fetta (smistati «NO» nella revisione finale)

- **Agenti**: «{n} permessi» conta le sessioni, non i permessi (da decidere con Paolo); `Registro::r1` solo `cfg(test)`; asserzioni-eco in `sintesi_per_stato`; `letter-spacing` della testata non provato.
- **Test instabile**: `claude-hook aiutante::eseguibile_vero_in_silenzio_senza_aprire_il_tubo` (soglia di 300 ms) può fallire sotto carico, anche in CI: lavoro a parte.
- **Casa / Comandi**: `colonne-comandi` e `chip-per-riga` ripetuti fra pannello e impianto; sotto-regole di tastiera senza test (Invio sul filtro già scelto, ↑ nei filtri, Tab sui filtri); salto di griglia e fuoco quando cambia l'indice con lo stesso filtro; «Non raggiungibile» per un istante durante una connessione voluta coi dati vecchi; nessun test per «Riprova»/«Collega» in `con_moduli`; commenti vecchi «vista Casa», «vista PC» fuori da `pagina_casa.rs`.
- **Collegamenti**: blocco Slint copiato da Casa (da estrarre se arriva una terza pagina sui Comandi); Narrator «Modifica» invece di «Modifica i collegamenti».
- **PC / Misure**: `radio_ricevute` azzera il valore voluto di entrambe le radio; la percentuale Bluetooth può sparire sotto l'ellissi con nomi molto larghi; `pc::riassunto` calcolato due volte per campione; chevron invece di frecce (decide Paolo); Maiusc+Tab debole in `misure_senza_radio_ne_volume`; commento «CUFFIE» in `batterie_bt.rs`.
- **Misure**: la Panoramica ferma ridisegna 3 fotogrammi ogni ~2 s (la carta PC), non confrontata con la partenza; la pagina PC sale di ~1 MB nelle prime dieci aperture e poi si assesta (come prima di F3).

### Da provare dal vivo (restano da F2)

- Permesso negato e concesso da Agenti, pillola, Coda e Panoramica con una sessione vera di Claude Code; permesso lungo; doppio clic vero su «Nega»; tocco, penna e touchpad; Narrator con UI Automation vera; anello del fuoco a 125 e 150 %.
- Pillola inerte durante l'armamento: con la pillola nuova in F4.

## Dopo F4 (dicembre 2026)

Registro di lavoro `.superpowers/sdd/2026-11-27-assistente-ridisegno-f4/`. Misure di chiusura nel CHANGELOG («Ridisegno F4, misure di chiusura»); la prova dal vivo con Paolo (Task 7, Step 6) è ancora da fare (vedi sotto).

### Misure: da decidere

- **RAM a riposo sopra la soglia: causa attribuita (ondata di correzione, 03/12)**. Rimisurata a schermo sbloccato, `--umore calm`, 7 corse alternate per exe: partenza 97f75ff **8,57 MB**, chiusura (9519d12) **9,08 (+0,51)**. Con build usa e getta: **senza il thread WinRT di «Non disturbare» 8,64 (+0,07, nella soglia)**, cioè il thread vale **circa 0,44 MB**; contorno senza `Path` (orecchie) e finestra a 456 non cambiano nulla oltre il rumore (−0,06 e −0,04). **Fermare il thread dopo la prima lettura non restituisce la memoria** (9,01): il costo è il caricamento di WinRT delle notifiche, che resta nel processo. Quindi non c'è una correzione che non cambi il comportamento: avviarlo solo quando serve sposta il costo al primo avviso o alla prima attività (poi resta) e ritarda di qualche millisecondo il primo allargamento. **Deciso da Paolo (03/12): si accetta** come prezzo di D4; la soglia a riposo diventa «+0,2 MB oltre al thread di Non disturbare». In attività (+1,0 MB) e col bloccante (+1,35 MB) il thread pesa poco (−0,1 e −0,3: lì WinRT si carica comunque) e il `Path` niente: il resto **non è attribuito** (candidati: glifi e icone nuove; la finestra a 456 non si può provare lì perché taglierebbe la pillola).
- **Bloccante a 540: «Consenti» solo con comandi brevi** (corretto nella revisione finale: il comando della foto non era «corto»). A sinistra dei pulsanti restano **302 px** per nome, stacco di 8 px e comando, **260 px** con «+N». Il comando è JetBrains Mono 12 (circa 7,2 px per carattere), il nome Inter 700 13 (circa 7,5). Con un nome di circa 10 caratteri il testo sta tutto, e quindi c'è «Consenti», fino a **circa 30 caratteri di comando senza «+N» e circa 24 con «+N»**; oltre, il nome si accorcia per primo e compare «Apri» (regola M3: «Consenti» solo col testo intero). Il caso della foto (`progetto-a` più «npm test -- checkout --watch=false», 34 caratteri) supera il limite; quello della bozza (`my-shop`, «npm test -- checkout», «+2») sta nel limite e dà «Consenti». Molti comandi veri di Claude Code (`cd … && cargo …`) sono più lunghi: «Apri» sarà frequente, ed è voluto (porta alla pagina Agenti, dove si legge il comando intero). **Da decidere con Paolo**: lasciarlo così, oppure un **bloccante più largo** (per esempio 640 px, circa 14 caratteri in più), che cambia §5.8 e allarga anche la finestra della pillola (quindi la RAM). Non si fa: comando sotto 12 px, né togliere la sessione dalla regola del testo intero.
- Non misurati dal vivo: sfumatura di 2,8 s del fatto guardato, «+N», Non disturbare, lati a riposo, avviso doppio entro 10 minuti. **03/12: Paolo dà l'ok al push senza la prova sulla sua isola** (che gira ancora l'exe del 27/11): la prova resta da fare installando la build di F4.
- **Ri-revisione dell'ondata di correzione**: due Minor di forma, il messaggio di un'asserzione in `test_ui.rs` (~7472) e un commento in `ponte.rs` (~681-684).

### Da dire a Paolo

- Il clic su un puntino sopra un'attività apre Agenti e non la Coda (precedenza diversa da F1, coerente con §5.4).
- Lo strumento («Comando», «Modifica») non si vede più nel bloccante (come nel brief e nella bozza).
- Attenzione larga 400 (ha fino a 2 pulsanti): la bozza da 280 non ne ha; «Apri» con testo tagliato resta con la tinta d'azione, non neutro; clic sulle orecchie 10 × 10 px apre il pannello; ritirata + bloccante senza schermo intero resta la linea rossa; da addormentata niente attività né fatti.
- Il fatto non mostra la durata («4:14» della bozza): allo Stop si perde `lavora_da`, il dato non c'è oggi.
- L'interruttore «Non disturbare» non si salva (vale fino all'uscita, D2); `AlarmsOnly` conta come Non disturbare.

### Minor rimandati dalle revisioni

- **Task 1 (arbitro)**: voce mostrata riconosciuta per `Instant` e non per id; `prossimo_cambio` chiede sveglie anche per elementi nascosti (innocuo); test non visti fallire prima.
- **Task 2 (Non disturbare)**: nessun test del percorso `attese_cambiate` → applica; separatore della voce a spunta scritto a mano; nessuna mutazione eseguita; `cfg_attr` dentro il commento `///` di `da_lettura_windows`; nessun nuovo tentativo se la registrazione dell'evento di Windows fallisce (scelta dichiarata).
- **Task 3 (riposo)**: `pillola_senza_aura_ne_timer` vieta «petalo-» in `pillola.slint` (può intralciare la luce del fatto); `caldo-4` inutilizzato in `tema.slint`; due commenti sull'aura; il nome `MARGINE_AURA` resta (toccarlo cambierebbe un test dei permessi).
- **Task 4 (attività e fatto)**: Minor in `task-4-review.md`.
- **Task 5 (attenzione e bloccante)**: Minor in `task-5-review.md`; scarti degli occhi nuovi da guardare dal vivo.
- **Task 6 (ponte)**: `scrivi_pulsanti` riscrive il modello due volte con «Apri» (sincrono, senza fotogramma in mezzo); `segna_visti_i_fatti` segna visti tutti i fatti, non solo quello mostrato (coerente con D3); `linea_della_ritirata_invariata` non può fallire per il cablaggio; commento di un test che nomina funzioni tolte; altri in `task-6-review.md`.

### Da provare dal vivo (Task 7, Step 6, con Paolo)

- Riposo coi lati; attività di Claude vera; fatto (visto e non visto: sfumatura di 2,8 s); avviso di prova (`--prova-avviso attenzione`) due volte in 10 minuti; permesso vero con Nega; Non disturbare dal menu e a schermo intero con un permesso (la pillola ricompare e sparisce); pillola inerte nei primi 600 ms; poi chiusura, push col suo ok e CI sui tre sistemi.

## Dopo F5 (dicembre 2026)

Registro di lavoro `.superpowers/sdd/2026-12-03-assistente-ridisegno-f5/`. Misure di chiusura nel CHANGELOG («Ridisegno F5, misure di chiusura»); la prova dal vivo con Paolo (Task 8, Step 6) è ancora da fare.

### Da correggere prima della prova dal vivo

- **Il tieni premuto di garage, cancelli e serrature non manda quasi mai il comando.** Con `finto_ha` acceso, la card del garage tenuta premuta 4,4–6 s ha mandato `cover.close_cover` in 5 prove su 43 (12 %), una sola volta; nelle altre la pressione è stata annullata. Causa (build usa e getta con `eprintln!`): `Ponte::moduli_scrivi_in` (`ponte/con_moduli.rs`, Task 6) annulla la pressione se l'id premuto non è una carta di modulo con azione delicata; gli id delle card della Casa (`casa/<entità>/<verbo>`, Task 7) non lo sono mai, e `moduli_scrivi_in` gira a ogni cambio di riassunto di un modulo (con il pannello aperto il PC dà un campione ogni pochi secondi). Diagnosi: `moduli_scrivi_in ANNULLA la pressione casa/cover.garage/chiudi`, poi `completato … premuto None … confermata false`. Correzione proposta: nell'annullamento saltare gli id di Casa (`azione_di_casa`), lasciando alla sola `delicata_dopo_dati` la loro validità, più un test col ponte vero che fa arrivare un campione del PC durante la pressione (il test del Task 7, `garage_si_chiude_dopo_4_s`, usa il servizio di prova senza campioni e non lo vede). Con la guardia di Rust questo difetto è sicuro (non parte nulla), ma l'azione non si può fare.
- **Il rifiuto della guardia non si vede** (Task 7 m1, ora più frequente per il difetto sopra): il riempimento arriva in fondo anche quando Rust ha già annullato la pressione, e alla fine non succede nulla. Due strade: `tieni-premuto` restituisce un `bool` e il componente non parte se Rust dice no, oppure «Non partito, riprova» su `Rifiutata` dopo una pressione piena.

### Misure: decise

- **Decisione di Paolo (05/12)**: accettati il costo del primo uso della ricerca (circa +2,3 MB sul riposo, poi piatta) e il cursore che lampeggia a velo aperto; nessuna correzione. Le righe qui sotto restano come misura.
- **RAM dopo la chiusura del velo: +1,7 MB oltre il riposo** (soglia +0,2 non rispettata; 3 corse: +1,63, +1,64, +1,80; stabile a 2 s e a 5 s). Aperto, scritto e chiuso 4 volte di fila: 12,74 → 13,91 → 14,30 → 14,48 → 14,42 MB, cioè un costo del primo uso (circa +1,2 MB) e non una perdita. Da attribuire con una build usa e getta (cache dei glifi e delle superfici di Skia? memoria del campo di testo? l'indice delle voci?) e poi decidere con Paolo: accettare come prezzo della ricerca, o liberare qualcosa alla chiusura.
- **RAM del velo, corsa di 25 cicli (ondata di correzione finale, 04/12, release e7d75f8, `finto_ha --casa-grande 40`, `--umore calm`, UIA + `PostMessage`)**: riposo 15,68 MB; ciclo 1 **17,07**, ciclo 2 17,64, poi gradini a 17,89 (ciclo 8) e 17,95 (ciclo 14), dal 14 al 25 piatta a **17,93-17,96** (ciclo 25 17,96; due campioni isolati più bassi, 17,59 e 17,46, rumore). Dal ciclo 1 al 25 +0,89 MB, ma dal ciclo 2 al 25 +0,32 e dal 14 al 25 +0,01: costo di avvio dell'allocatore che si ferma, non una perdita che cresce. Resta il costo del primo uso (+2,3 MB sul riposo). **NON chiuso: la soglia «nessuna crescita» è mancata fra il ciclo 1 e il 25 (+0,89 MB)**, assestamento fino al ciclo 14 e poi piatta; spec §11 ora dice «nessuna crescita dopo l'assestamento (seconda metà della corsa)», segnata **da confermare con Paolo**. Il confronto col primo ingresso in un'altra pagina (Casa, Coda) non è stato fatto. Decisione a Paolo.
- **Velo fermo ≠ «solo battito»**: il cursore del campo lampeggia (2 fotogrammi ogni ~530 ms, ~3,8 ridisegni al secondo finché il velo è aperto). È di Slint (`TextInput`), non un timer nostro. Se Paolo vuole il velo davvero fermo: cursore fisso, oppure campo senza il lampeggio.
- **Il circa +1 MB in attività di F4**: 97f75ff 9,47 MB, ceab748 10,79, d866aab 10,70 (F5 non lo cambia). Attribuiti: la luce della pillola circa 0,3 MB (variante senza luce 10,54 contro 10,83), il thread di «Non disturbare» circa 0,1 MB; restano circa 0,8–0,9 MB senza spiegazione. Se interessa, nuove varianti usa e getta (finestra e regione di `finestre.rs`, ContornoIsola, cronometro, arbitro).
- Rispettate: RAM a riposo +0,06 MB (8,93 → 8,99), CPU a riposo 0,011 % (≤ 0,05), CPU della ricerca 0,56 % di media e 1,04 % di picco (nessuna soglia scritta: dato), Coda ferma 36 fotogrammi in 12 s (solo battito), tieni premuto con fotogrammi solo durante la pressione.

### Da dire a Paolo

- **Decisioni del coordinatore del 03/12 da confermare**: D1 dalla ricerca nessun comando diretto (Invio apre la pagina con l'elemento scelto; solo il collegamento parte); D2 la riga «Chiedi a HIRIS» non conta negli 8 risultati e c'è anche senza risultati; D3 le voci raggruppate (più di 2) si aprono sul posto, un permesso non si raggruppa mai; D4 tieni premuto anche con Spazio, mai con Invio; D5 niente voce «Garage aperto da 40 min» (serve una sorveglianza dello stato nel tempo).
- **Ruling del registro**: la ricerca non si apre (Ctrl+K, lettere, pulsante) quando c'è un «Consenti» possibile: chiudere il permesso prima; una sessione con un permesso, dalla ricerca, apre la riga di Agenti ma non il permesso; dopo Invio il fuoco va sull'elemento aperto; nessun pulsante «tieni premuto» nelle voci della Coda; «comincia a scrivere» accetta anche Maiusc (per le maiuscole); la parola chiave «luce» di Casa (oltre a «luci») fa comparire «N luci accese» anche cercando una lampada (T1 m3: confermare o togliere).
- **Titoli dei gruppi della Coda** («Notifiche di Casa: N avvisi», «Dispositivi Bluetooth scarichi: N», «Scorciatoie da sistemare: N»): da rivedere nella prova dal vivo; quello delle scorciatoie oggi non si forma mai (al più 2 voci).
- **Righe della Coda su due linee** (titolo e «livello · modulo») dove la bozza ha una riga sola; «vai» è un pulsante da 32 px.
- **Narrator** non può tenere premuto: va bene così (decisione di Paolo, 04/12); chi usa solo Narrator non apre garage e serrature da isola. Il conto dei secondi per Narrator c'è solo col movimento ridotto (T6 m4 residuo, una riga in `tieni.slint` se servirà).
- **Aperto tutta F5**: AltGr vero (AltGr+è, AltGr+E) mai provato su una tastiera italiana; garage, cancello e serratura veri solo con il suo sì.

### Minor rimandati dalle revisioni

- **Task 1 (ricerca pura)**: id di una risposta = posizione nel vettore (`risposta:pc:{i}`) e `scelta_dopo` può seguire la riga sbagliata; testo di sola punteggiatura mostra i primi 8 elementi qualsiasi; «luce» in più rispetto al brief (vedi sopra); testo della spesa verificato con `starts_with/ends_with`; `Voce.parole` mai provato su un oggetto; import non ordinati (nessun rustfmt in CI); test di `casa::risposte` senza il caso Disconnesso.
- **Task 2 (velo e tasti)**: `sed -i` su `pannello.slint` (violazione di processo, diff controllato); `velo_fondo_all_82` non può fallire per il task; TDD al contrario (`ctrl_k_con_bloc_maiusc`, Spazio non mutati); riga scelta senza il bordo della bozza e luce di HIRIS più forte di «tenue» (da guardare nel giro grafico); un `Fuoco` con `chiede` che diventa vero da Rust a velo aperto può togliere il fuoco al campo (manca una regola §13.1); la finestra dei risultati salta all'ultimo blocco passando col mouse sopra HIRIS; il confronto degli esiti nel test del doppio clic resta `[] == []`; il pulsante «Cerca» con un «Consenti» sullo schermo non fa niente, in silenzio; la finestra dei risultati con la scelta su HIRIS non ha un test proprio.
- **Task 3 (il ponte della ricerca)**: l'`Indice` conservato in `ricerca` serve solo ai test (`apri_risultato` usa `ricerca_voci`); commento duplicato `con_ricerca.rs:201-205`; `invio_su_dispositivo_apre_casa_sulla_card` guarda l'ottimismo e non il conteggio degli esiti; `invio_su_scena_non_la_attiva` con due `sleep(300 ms)` (controllo negativo a tempo, da tenere d'occhio in CI); per `hiris` il fuoco del dock è sulla Panoramica e nessuna scheda è attiva (`pannello.slint:532`); su Agenti un secondo Invio sulla riga senza permesso esegue `azione-pagina`; con 0 risultati Invio lascia il velo aperto e il campo senza fuoco; Ctrl+Invio su HIRIS non accende `da-tastiera`; ritocchi al test `dopo_l_apertura_un_secondo_invio_non_comanda`; test scritti dopo il codice. **Da guardare nella revisione finale (fuori scope della ri-revisione)**: un secondo Invio dopo l'apertura dal velo di Collegamenti come Modulo lancia un collegamento; la Panoramica aperta come Modulo col fuoco su «Nega» fa negare un permesso al secondo Invio (possibile estensione della guardia di 600 ms a ogni apertura dal velo).
- **Task 4 (Coda come funzione pura)**: i gruppi `pc.bt` e `sistema.scorciatoia` hanno entrambi `modulo = "pc"`; una chiave sola fra livelli diversi (`emessi` per `(chiave, livello)` e `aperti` per chiave: oggi nessun caso); gli helper di test cambiano la fonte e lasciano `destinazione: "coda"`; `livello_indice` duplica `Livello::peso`; mancano due casi di test (gruppo aperto con voce estranea intercalata, gruppo con «Tutte» e altri livelli); la guardia D3 guarda solo `permesso.is_some()` (un pulsante delicato di una voce non-permesso non la farebbe scattare); `gruppo_aperto_con_una_voce_estranea_in_mezzo` asserisce `r[0]` solo con `matches!`.
- **Task 5 (la Coda completa)**: nome per Narrator «Vai a Agenti» (in italiano «ad Agenti») composto in Slint e non in Rust; **il fuoco sulla riga segue l'indice e non la voce** (§13.1, da rimettere a posto nel giro grafico); `apri-coda` con la voce sparita apre il primo permesso invece di nessuno; i modelli si scrivono a Coda non ancora aperta (`coda_riga_di_voce`); il valore -6 «nessuna icona» è un numero magico in tre posti; `l_helper_dei_test_come_il_ponte` non copre la vista «Tutte» né «vai»; l'hook `on_vista_cambiata` resta in `pannello()` (toglierlo toccherebbe i corpi dei test dei permessi); m3 senza test proprio; test scritti dopo il codice.
- **Task 6 (tieni premuto)**: il trucco `if (root.corsa > 4)` in `inizia()` (seconda lettura senza test; strada più pulita: `animation-tick()`); `a_riposo_nessuna_animazione` non controlla del tutto ciò che dichiara e dipende dalla somma dei `passa` (100 ms di margine sul battito); `esegui_delicata` dice «sconosciuta» per un'azione confermata; doppia scrittura di «è ancora delicata?» che ricostruisce `moduli_ui()` per un booleano; nome della carta ancora «…, azione: Chiudi» sulle carte dei moduli; nessun test per il collegamento `on_tieni_*` → `Ponte`; la metà del test che legge `tieni.slint` è legata alla formattazione; `Esito` scartato in `ponte.rs:2052`.
- **Task 7 (garage, cancelli, serrature)**: `Esito::SenzaEsecutore` copre anche «casa non connessa» e «stato non più valido» (nome fuorviante); il verbo è una stringa (`enum Verbo` toglie il caso `_ => "chiudi"`); `garage_si_chiude_dopo_4_s` non usa il finto HA ma il servizio di prova non connesso più un registro; manca un test esplicito «il termostato resta in lettura»; due ritocchi con `sed` (violazione di processo); riempimento a 0 con la pagina che scorre: artefatto del test (salto di 2 s), non difetto.

### Da provare dal vivo (Task 8, Step 6, con Paolo)

- **Prima: la correzione del tieni premuto** (sopra), poi garage, cancello e serratura veri solo con il suo sì.
- Ctrl+K e «comincia a scrivere» su tastiera italiana (con AltGr: AltGr+è e AltGr+E non devono aprire né scrivere; Ctrl+K con Bloc Maiusc sì); ricerca di una luce, di una sessione e di un collegamento; Ctrl+Invio su HIRIS; la Coda con le notifiche vere di Casa, il raggruppamento e «vai»; Narrator sulla ricerca e sul tieni premuto; poi chiusura, push con il suo ok e CI sui 3 sistemi.

### Richiesta di Paolo del 03/12: revisione e allineamento grafico di tutta isola (dopo F5)

Dopo F5, in coda: un giro di revisione e **allineamento grafico di tutta isola** (pillola, cornice, pagine, ricerca, Coda, Impostazioni, Gestione) al linguaggio UI/UX scelto ad oggi (spec ridisegno §5.2, bozze `tc-*`).
- **Chi e come**: specialisti UI/UX su un'istanza di prova a 100 e a 175 %; elenco di correzioni con priorità; poi un giro di correzione. Non una fetta di funzioni.
- **Ingressi già pronti**: le foto di `task-8-foto\` (ricerca e Coda a 100 e 175 %, Casa con il garage a un terzo di pressione) e le differenze elencate nel CHANGELOG: il velo che lascia leggere la pagina sotto e la scritta «RISULTATI» che si sovrappone al filtro; riga scelta senza bordo e luce di HIRIS più forte della bozza; «risponde qui» mancante; righe della Coda su due linee; «Tutte» senza icona e «Aspetta te» contro «Ti aspetta»; nessuna scheda attiva nella vista HIRIS (T3 m5); fuoco della Coda per indice (T5 m2); il pulsante «Cerca» muto con un «Consenti» (T2).

### Richiesta di Paolo del 05/12: modulo «Musica» (dopo il giro grafico)

In coda dopo il giro di allineamento grafico (insieme a Focus o subito dopo): **cosa sta suonando nel PC**, da qualsiasi app, col servizio media di Windows (`GlobalSystemMediaTransportControlsSessionManager`, a eventi, niente polling).
- **Proposta di partenza (accettata da Paolo)**: pillola media ~290 con copertina piccola, titolo e **linea di avanzamento aggiornata ogni pochi secondi**; **icona «in riproduzione» ferma, niente onda dal suono vero** (leggerezza); gesti di lato sulla pillola = brano successivo/precedente; pagina «Musica» con copertina, titolo, artista, comandi e app di provenienza; Narrator «In riproduzione: titolo, artista».
- **Fuori**: testi delle canzoni, Spotify Web API, isola tinta col colore della copertina.
- **Da decidere nello studio**: opzione per nascondere il titolo nella pillola (riservatezza); Linux via MPRIS, macOS dopo o ridotto (nessuna API pubblica); misura RAM con brano in riproduzione e a riposo.

## Dopo il giro grafico (dicembre 2026)

Il giro di allineamento grafico di tutta isola è chiuso (Task 1-11c). Voci della revisione non fatte, col perché:
- **FE B4, Collegamenti copia della Casa**: è un rifacimento della pagina, non una correzione visiva; va in una fetta sua.
- **FE B8, testata di pagina in Impostazioni**: UI/UX non la chiede (la barra della finestra e la testata di sezione dicono già dove si è).
- **Barra di scorrimento del contenuto web di Gestione**: il riquadro web è del motore (wry), non di Slint; si può stilare solo la barra del piano B (fatto: `Tema.fascia-cursore`).
- **Pulsanti della pillola 30 / r 8**: la pillola resta ferma in questo giro (540 × 40 del bloccante, misure e tempi dei test M3); si rivedono quando si tocca la pillola.
- **Peso 700 dei pulsanti della pillola**: `Pulsante` usa `Tema.peso-pulsante` e la pillola non lo sovrascrive, quindi il grassetto arriva anche ai suoi pulsanti. Nel bloccante la larghezza è fissa (`geometria_bloccante_ferma` regge); nell'attenzione allargata la larghezza va da 64 a 120 e cresce col grassetto. Resa cambiata senza che il piano lo dicesse: da rivedere quando si tocca la pillola.
- **Chiusura del pannello di 340 ms invisibile** (preesistente): `chiudi` nasconde subito, quindi l'animazione `Moto.chiudi` non produce effetto; apertura e chiusura non hanno tempi uguali a vista.
- **Banner Agenti «Claude Code da aggiornare» con sessioni presenti**: oggi lo stato appare solo senza sessioni; con sessioni serve un posto nella testata che oggi non c'è.
- **Conferma in linea per «Scollega» / «Togli la chiave» in Agenti**: oggi la conferma sta nella card, con una forma diversa dalla conferma in linea delle Impostazioni; da unificare con un componente solo.
- **Pillola bloccante più larga**, se si vuole «Consenti» con comandi lunghi: oggi 540 × 40 fissa (regole M3, «Consenti» solo col testo intero); decisione di Paolo.
