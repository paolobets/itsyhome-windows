# isola — lista del test finale unico

Dal 15/12/2026 Paolo fa **un solo test dal vivo alla fine** di tutto lo sviluppo (G0+G1, G2 Focus, G3 guardiano e i punti successivi). Ogni fetta aggiunge qui le sue voci da provare e le decisioni prese a nome di Paolo, che lui conferma o corregge nel test. Il push del ramo `v3-assistente` avviene dopo il test e con il suo ok.

## Come avviare la prova
- Chiudere l'isola in uso (oggi gira da `C:\Work\Sviluppo\itsyhome-windows\target\release\assistente.exe`).
- Avviare l'exe di prova costruito alla fine dello sviluppo dall'HEAD del ramo (percorso indicato nel messaggio finale).

---

## G0 + G1 — Panoramica da 5 a 8 moduli e Musica (codice fino a 750b211)

### Da provare
- [ ] Brano vero (Spotify, YouTube in Edge/Chrome): carta «Musica» in Panoramica e pillola con copertina 16×16, nome, linea d'avanzamento in fondo.
- [ ] Avvia/pausa dalla carta e dal clic sulla copertina della pillola (un comando per clic; il clic sul nome apre il pannello).
- [ ] Rotella sopra la pillola: volume del PC.
- [ ] Brano che cambia: titolo e copertina nuovi, nessuna copertina vecchia. **Guardare se la pillola sparisce e ricompare per un attimo** (M1: lo stato «Changing» di Windows vale «fermo»; se succede, si corregge).
- [ ] Pausa: l'attività sparisce dalla pillola dopo 5 s; la carta torna «Niente in riproduzione» dopo 10 min.
- [ ] App della musica chiusa: pillola a riposo, carta «Niente in riproduzione».
- [ ] Clic sul corpo della carta: porta davanti l'app che suona.
- [ ] Musica spenta in Impostazioni › Isola › MODULI: sparisce da Panoramica, ricerca e pillola; riaccesa torna.
- [ ] Claude al lavoro insieme alla musica: la pillola mostra Claude con «+1».
- [ ] Permesso di Claude con 5 moduli: la voce copre la prima riga, nessuna carta si sposta, la carta coperta dice «Aspetta».
- [ ] Orologio con 6 moduli (con il Focus): compatti nella fascia, «Tutte le app».
- [ ] Firefox (se usato): la riga della carta non mostra un codice tipo «308046B0AF4A39CB» come nome dell'app.
- [ ] Narrator: copertina letta come pulsante «Pausa, <titolo>»; a pillola a riposo la zona non viene letta.
- [ ] (15/12, prova automatica con sessione muta: lettura di titolo, artista, app, stato, avanzamento, avvia/pausa dalla carta e chiusura del lettore OK; NON viste perché il PC era bloccato: copertina nella pillola, nome Narrator della copertina, clic sulla copertina, sfarfallio della pillola.)
- [ ] Prova automatica muta da RIFARE a PC sbloccato (un agente, ok di Paolo): pillola, copertina, clic sulla copertina, Narrator vero, e registrare `LastUpdatedTime` della linea del tempo al cambio di brano (se Windows non lascia la data vecchia alla linea vecchia, la correzione «linea del brano di prima» va tolta).
- [ ] Misura RAM/CPU con una musica che suona e con una sessione in pausa (a riposo, nessuna sessione: fatto, vedi CHANGELOG).

### Da decidere
- [ ] **RAM della Musica accesa: +0,54 MB** a riposo (thread `media`, DLL del servizio media di Windows, carta e scheda). Accettarla come fu per «Non disturbare»?

### Decisioni prese a nome di Paolo (da confermare)
Le decisioni D1–D9 del piano (`docs/superpowers/plans/2026-12-11-assistente-g0-g1-panoramica-musica.md`, «Decisioni del coordinatore») e queste:
1. In G1.1 la Musica è entrata in elenco prima di essere collegata (carta «In attesa di dati» per 3 task locali).
3. Un modulo nuovo entra nell'ordine subito dopo quello che lo precede (spec §6), anche con configurazioni salvate parziali.
4. Con 7–8 moduli la frase della fascia dell'Orologio può accorciarsi (oggi al più 5 moduli) — da rivedere in F6.
9. «Fermo» dà un compatto nell'Orologio (informazione utile, una riga).
10. Il modulo della voce mostrata non dà anche un compatto (niente doppione).
11. La chiusura di G0 è confluita in quella di G1.
12. Un modulo senza pagina (la Musica) non ha scheda nel dock.
13. Descrizione della riga in Impostazioni: «Cosa suona sul PC, nella Panoramica e nella pillola.»
14. Il titolo del brano nella carta si accorcia a ~113 px quando c'è l'azione («Bohemian…»); Narrator lo legge intero.
15. «Fermo» di Windows trattato come la pausa.
16. Nome dell'app dall'id di Windows: dopo l'ultimo «!», senza «.exe», senza il suffisso hash dei pacchetti, ultimo segmento dopo «.», tabella dei nomi noti, iniziale maiuscola.
17. La lettura con un brano vero è rimandata a questo test.
18. Copertina decodificata con il decodificatore di Windows; se fallisce si perde solo la copertina.
19. La copertina si rilegge al cambio di brano e nei primi 5 s (molte app mandano prima il titolo e poi la miniatura).
22. Clic sulla pillola Musica → apre la Panoramica (la Musica non ha pagina).
24. L'avanzamento nella pillola si ridisegna al passo di 2 s come il cronometro.
25. La copertina non prende il fuoco da tastiera (la pillola non lo prende mai); per Narrator è un pulsante.
26. Lo sfarfallio M1 al cambio brano si guarda in questo test prima di correggerlo.
27. Titolo e artista ripuliti e tagliati a 200 caratteri, nome dell'app a 40.
28. La misura con musica che suona è in questo test.
(Numerazione dei «Ruling» del registro di lavoro; mancano i numeri puramente di processo.)

---

## Prove dal vivo rimandate da prima
- [ ] **M2** (17/11): elenco nei `task-N-report.md` della cartella `.superpowers/sdd/` di M2.
- [ ] Rimandati di F1/giro grafico: `docs/superpowers/plans/2026-11-20-assistente-ridisegno-f1-rimandati.md` (sezioni «Dopo F2», «Dopo il giro grafico»).

---

## Decisioni di Paolo (15/12/2026, domande in blocco)
- Push del ramo `v3-assistente` per la sola CI a fine di ogni fetta: sì. Tag, rilasci e merge dopo il test finale.
- Prova automatica della lettura media con una sessione muta dell'agente (mai la musica di Paolo): sì.
- Mail: Gmail con OAuth in sola lettura; token cifrato con DPAPI, mai in chiaro; niente invio.
- Riscrivi ovunque e Documenti: chiave API normale (non admin) di Paolo cifrata con DPAPI; ogni invio solo dopo un gesto esplicito, con anteprima del testo; nessun invio automatico.
- Prova del velo del guardiano (G3.0): un agente può coprire lo schermo per 5 s, con chiusura automatica ed Esc, a PC sbloccato.
- Durante il Focus con «Solo Claude ti disturba»: la pillola mostra il conto alla rovescia del Focus (con «+N»); passano comunque solo i permessi di Claude (D25 del piano G2-G3).
- Il guardiano ferma anche al cambio di scheda nel browser davanti (gancio sui cambi di titolo, solo a guardiano acceso; D15).
- Picco di RAM/CPU del velo aperto: solo da riportare; ci si ferma solo se a velo chiuso non torna ai valori di riposo.
- **Velo B (16/12):** fondo Windows a tinta unita + card al centro. Misura di G3.0: a velo aperto +3,6 MB e 1,2 % di CPU; dopo la chiusura resta circa +1,5 MB (primo disegno del testo), accettato.

---

## G2 — Focus (codice fino a f988b22)

### Da provare
- [ ] Ogni modalità: Avvia, carta, pillola con il conto alla rovescia, Pausa/Riprendi, +5 min, Ferma, «Focus finito» alla fine naturale.
- [ ] Gioco: la pillola si ritira (a pannello aperto e chiuso) e torna allo Stop.
- [ ] Sonno con il Non disturbare manuale già acceso: allo Stop resta acceso (si spegne solo la parte del Focus).
- [ ] Modalità con pausa della musica: la musica si ferma all'avvio se suonava, NON riparte allo Stop.
- [ ] Riavvio di isola durante una corsa: riprende senza rimettere in pausa la musica.
- [ ] Pagina Focus: elenco delle modalità e dettaglio, tastiera (Tab, frecce, ←/Backspace per tornare all'elenco, Esc chiude), rotella sul tempo, Narrator.
- [ ] Gioco: un permesso di Claude fa uscire la pillola dalla ritirata; poi torna ritirata.
- [ ] Focus spento in Impostazioni con una corsa in corso: la corsa si ferma senza «Focus finito» e gli effetti si tolgono.
- [ ] Sospensione del PC durante una corsa: al risveglio il conto alla rovescia è giusto (tempo di muro) e la fine arriva al momento giusto.
- [ ] Uscita da isola con una corsa in corso: gli effetti si tolgono; alla riapertura la corsa riprende.
- [ ] Riavvio durante un Gioco: la pillola parte ritirata e un clic sulla linea in alto passa all'app sotto (correzione I1); può esserci un lampo della pillola prima che si ritiri.
- [ ] Uscita durante un Gioco: guardare se la pillola lampeggia un attimo.
- [ ] Riavvio durante un Gioco: la pillola si ritira appena la sua finestra esiste (dalla revisione finale di G2, I1, il Focus si installa dopo: al più un lampo della pillola all'avvio), il passaggio del mouse la richiama (al più un giro di ritardo) e **un clic sulla linea passa all'app sotto** (barra delle schede o titolo di una finestra massimizzata).

### Da decidere
- [ ] **RAM del Focus in corsa con il conto alla rovescia visibile: +1,25 MB** (fisso). A riposo il Focus costa +0,03 MB.

### Decisioni prese a nome di Paolo (da confermare)
- Le decisioni D1–D14 e D26–D28 del piano (D15 e D25 già confermate da Paolo; D16–D24 sono di G3) `docs/superpowers/plans/2026-12-15-assistente-g2-g3-focus.md` («Decisioni del coordinatore»).
- In pausa, oltre 1000 minuti, il testo passa alle ore («In pausa · 24 h»): succede anche normalmente col Sonno messo in pausa di giorno.
- Il conto alla rovescia arrotonda i secondi per eccesso (mai «0:00» mentre corre).
- Un Sonno avviato a ridosso della sua ora di fine (es. 6:59:59 con fine alle 7:00) dura meno di un secondo e dà subito «Focus finito».
- La notte del passaggio all'ora legale, un'ora di fine inesistente (2:00–2:59) fa finire il Sonno un'ora dopo il testo della carta.
- «+5 min» non fa ripartire una corsa già finita.
- Dopo «Ferma», da tastiera, il fuoco va sulla riga della modalità (un secondo Invio non fa ripartire la corsa).
- Se un file di configurazione ha la sezione Focus rovinata, si azzera solo quella sezione; una corsa salvata assurda (oltre 34 h, valori incoerenti) si scarta.
- «Ferma» premuto nei millisecondi fra la fine e la sveglia dà comunque «Focus finito».
- Una corsa che finisce a pannello aperto è segnata come vista alla chiusura: con Non disturbare «Focus finito» non compare nella pillola.
- Nella pagina Focus, con tempi lunghi (es. «10:00:00»), il valore scende da 40 a 26 px per stare accanto ai pulsanti.
- Se il Focus si spegne con la sua pagina aperta, il pannello torna alla Panoramica.
- Durante una corsa, scegliere un'altra modalità nell'elenco non cambia nulla.
- Interruttori delle regole e rotella del tempo agiscono solo a Focus fermo (spec §7.2); col Focus spento le azioni non fanno nulla.

## G3 — guardiano del Focus (codice fino a 1cdc1e4)

### Da provare
- [ ] **Per primo:** col velo aperto isola resta viva (nessuna riga di blocco in `diagnosi.log`), anche col menu della tray aperto 20 s e con Alt+Spazio sulla card.
- [ ] YouTube in Chrome/Edge da una finestra nuova **e** da una scheda nuova nel browser già davanti (D15).
- [ ] Discord come app; X (anche con Edge su un profilo, con «e altre N pagine» e con Firefox in finestra privata).
- [ ] Una parola propria; una parola uguale al nome del profilo di Edge (es. «lavoro») ferma ogni finestra di Edge: va bene così?
- [ ] Nessun falso allarme: una pagina con «Redditi» o «discordia» nel titolo non apre il velo.
- [ ] Titoli veri dei browser: Opera GX, Arc, Zen, Floorp (il nome del browser in fondo al titolo si toglie bene?).
- [ ] App dello Store (Netflix da Microsoft Store, sotto `ApplicationFrameHost`): oggi **non** viene fermata; i siti nel browser sì.
- [ ] «Torna indietro» con Invio, con Esc, col clic e con Alt+F4 sulla card: la finestra si riduce a icona e il velo non si riapre subito sulla stessa finestra.
- [ ] «Apri comunque» dopo 3/5/10 s (si abilita solo a respiro finito, solo col clic; con Invio no); poi la finestra lasciata stare per 5/15/30 min.
- [ ] «Apri comunque» si attiva anche con un clic senza muovere il mouse: va bene, o vuoi un gesto in più?
- [ ] Fuoco della tastiera sopra un browser appena aperto (D17): Invio/Esc arrivano al velo?
- [ ] I clic sul fondo scuro non fanno nulla e non arrivano all'app sotto; nessun lampo del fondo prima della card.
- [ ] La card non si riduce a icona (Win+M, Win+Giù, menu di Alt+Spazio con «Riduci a icona» disabilitato) e resta fuori da Alt+Tab.
- [ ] Un permesso di Claude col velo aperto (e nei 260 ms degli occhi contenti dopo «Torna indietro»): il velo si chiude e il permesso si vede.
- [ ] Uscita da isola col velo aperto: il velo sparisce.
- [ ] Due monitor, anche con scale diverse: velo sul monitor della finestra, card centrata.
- [ ] Narrator sul velo (titolo, «Apri YouTube comunque · 4» come pulsante non attivo); movimento ridotto (cerchio fermo, parola che cambia).
- [ ] Velo lasciato aperto 2 minuti: si chiude da solo; al primo evento dopo si riapre (va bene così?).
- [ ] Sospensione del PC col velo aperto: al risveglio isola resta viva e il velo si chiude o resta usabile.
- [ ] Conteggi nella pagina Focus («Oggi: N fermate · M volte indietro»).
- [ ] Impostazioni › Focus: liste, parole proprie (oltre 20 parole o 300 caratteri: nota sotto il campo che resta), durate; Focus spento → sezione inattiva; cambiare qualcosa col velo aperto non lo chiude. Scrivere una parola e chiudere la finestra senza Invio: la parola si perde (come le soglie).
- [ ] Finestra di gestione di ItsyHome mai fermata, nemmeno con una parola che la toccherebbe.

### Da sapere
- Velo B (G3.0): a velo aperto +3,6 MB e 1,2 % di CPU; dopo la chiusura circa +1,5 MB (primo disegno del testo), accettato il 16/12.
- A riposo: guardiano spento −0,06 MB; guardiano acceso senza differenze misurabili.

### Da decidere
- [ ] Costo dei ganci col guardiano acceso con il browser davanti (misura a riposo: nessuna differenza).

### Decisioni prese a nome di Paolo (da confermare)
- D16–D24 e D28 del piano (D15 confermata il 15/12; velo B scelto il 16/12).
- Il guardiano è una pausa gentile, non un blocco: la gestione di ItsyHome si esclude per nome del file.
- «Torna indietro» riduce a icona con la chiamata che non aspetta l'app (un browser bloccato non blocca isola).
- Il controllo del blocco (10 s) usa il timer di Windows, così menu e trascinamenti non chiudono isola; dopo la sospensione non scatta.
- Una parola si cerca anche dentro altre parole; i siti di serie solo a parola intera. Minimo 2 caratteri per parola.
- Un campo rovinato nella configurazione del guardiano torna al predefinito da solo, senza toccare gli altri.

## H1 — Rispondere a Claude e storico (codice fino a 8a67b45)

### Da provare
- [ ] **Per primo, la voce `Stop`** (§2.3): quale forma (exec, oppure shell col percorso 8.3 delle sole cartelle) sveglia davvero Claude e gli porta lo stderr come promemoria; poi si toglie l'altra. Che `async` + `asyncRewake` insieme non blocchino il terminale (D4). **Se nessuna forma sveglia Claude, riprovare con `STOP_CON_ASYNC = false` (voce senza `async`) prima di togliere la casella** (con l'ok a cambiare `async_solo_dove_serve`, P8).
- [ ] Il turno dopo il risveglio non è limitato dal tetto di continuazioni degli `Stop`.
- [ ] I file di un `NotebookEdit` e di un `MultiEdit` compaiono nello storico (D12).
- [ ] Risposta dal terminale con la casella aperta: l'attesa si annulla e la casella sparisce.
- [ ] Risposta da isola e dal terminale quasi insieme: annotare cosa succede.
- [ ] Chiusura del terminale con la X durante l'attesa.
- [ ] Windows Terminal e PowerShell da solo.
- [ ] Tempo di ripartenza di Claude dopo l'Invio.
- [ ] Un permesso che arriva con del testo nella casella: la casella cede al permesso e torna col testo intatto.
- [ ] Clic sulla pillola («Claude ha finito») e «Rispondi» nella Coda: il fuoco va nella casella.
- [ ] **Invio ignorato per 600 ms** quando il fuoco arriva nella casella dalla pillola, da «Rispondi» o dal ritorno dopo un permesso, senza avviso: è voluto (un Invio di troppo non manda la bozza), da sapere.
- [ ] Narrator sulla casella e sulla pillola («Claude ha finito, <nome>. Invio per rispondere.»).
- [ ] Aggiornamento del collegamento: l'anteprima mostra la voce `Stop` nuova («di una forma precedente»).
- [ ] Storico con tre sessioni in parallelo: esiti, file, una chiave finta incollata nella richiesta e nascosta; ricerca; «Copia richiesta»; «Cancella lo storico».
- [ ] **«Copia richiesta» negli appunti veri**: incollare DOPO che la finestra che ha copiato si è chiusa (il proprietario degli appunti è una finestra di soli messaggi distrutta a ogni copia).
- [ ] Narrator sulle intestazioni dei giorni dello storico («OGGI», «IERI», «VEN 18 DIC»), che la tastiera salta.
- [ ] Un `idle_prompt` vecchio (arrivato da un turno precedente) può dare un falso «Claude non ha ripreso»: guardare se capita.
- [ ] `settings.json` cambiato da fuori dopo l'avvio di isola (un'altra copia o un altro strumento rimette la voce `Stop` vecchia): isola continua ad aprire attese fino a «Riprova» o al riavvio, e la risposta non arriva (revisione finale, m6). Lo segnala solo il «non ha ripreso» dei 60 s.
- [ ] L'uscita con codice 2 dell'`isola-hook.exe` vero, con il testo su stderr (revisione finale, m12: nessun test automatico fa uscire con 2 l'exe vero).
- [ ] Processo dell'aiutante dormiente nel Task Manager: circa 1 MB per sessione ferma (§2.8).

### Da sapere
- A riposo (Claude collegato, nessuna sessione): H1 di serie −0,13 MB e −0,003 % di CPU rispetto a `4583269` (soglia +0,2 MB rispettata); con risposta e storico spenti nessuna differenza misurabile.

### Da decidere
- [ ] La forma della voce `Stop`: costanti `FORMA_STOP` (oggi `Exec`) e `STOP_CON_ASYNC` (oggi `true`) in `crates/claude-hook/src/installa.rs`.

### Decisioni prese a nome di Paolo (da confermare)
- **D1–D25 del piano** `docs/superpowers/plans/2026-12-16-assistente-h1-risposta-storico.md` («Decisioni del coordinatore»).
- **P1–P28 del pre-flight** (`.superpowers/sdd/2026-12-16-assistente-h1-risposta-storico/preflight.md`, §3). **P2, P3, P4 e P6 si scostano dalla lettera della spec §2.5/§2.7** per tenere intatti i test dei permessi: `Risposta` resta `Copy` e il testo ha un tipo suo (`RispostaUtente`); i test dei permessi non si estendono, se ne aggiungono di nuovi; `EventoHook` non cambia e i dati nuovi viaggiano accanto (`DatiEvento`); il `Debug` a mano di H1-9 sta su `DatiEvento`, non su `EventoHook`.
- **Scelte della spec §10 che riguardano H1**: (2) storico in `%LOCALAPPDATA%`, 100 lavori, oscuramento dei segreti riconoscibili, nomi dei file e mai percorsi, file da `PreToolUse`; (3) tetto di 4 attese di risposta, il clic sul «fatto» apre la casella; (4) «Rispondi dall'isola» e storico accesi di serie, l'interruttore non riscrive `settings.json`; (12) un permesso sospende la casella, che torna dopo; (13) oscuramento solo sulle forme note di chiavi; **C1** campi sconosciuti conservati (`extra`); **C2** `asyncRewake` senza prova preliminare, due forme della voce `Stop` decise al test finale.
- **Scostamento da spec D17/P14 e §2.4**: dopo l'Invio le notifiche non chiudono lo stato della casella e non spostano il riferimento dei 60 s (l'`idle_prompt` arriva proprio quando il risveglio è fallito); fanno eccezione `agent_needs_input` ed `elicitation_dialog`, che contano come ripresa. Lo stato resta, con «Claude non ha ripreso: guarda nel terminale.», finché arriva un evento di lavoro, un nuovo `Stop` o la sessione sparisce. La spec non è stata riscritta: spec e codice divergono finché Paolo non decide.
- **Testi dell'interfaccia scelti dagli implementatori (Task 8)**: «Lo storico non si può leggere, per ora.» (file presente ma illeggibile); «Nessun lavoro con queste parole.»; il segnaposto «Progetto o richiesta» del campo Cerca; la conferma «Cancellare lo storico?» con «Si tolgono tutti i lavori salvati su questo PC; non si possono riavere.»; l'errore «Lo storico non si è potuto cancellare. Riprova.».
- **Decisioni del controllore durante i task** (forma breve; tra parentesi il costo se è sbagliata):
  - Task 1: la spec §1.7 prevale sul brief: `extra` si conserva anche dove il codice ricostruisce le strutture (moduli, Focus, limite) e le voci intere sconosciute restano (costo: qualche riga in più per riprendere l'`extra`; nessun effetto visibile).
  - Task 3: il `Debug` di `Uscita` è scritto a mano (spec §1.5) invece che derivato come diceva il brief (costo: un `Debug` a mano in più).
  - Task 4: nella forma shell si accorciano al percorso 8.3 solo le cartelle e il nome `isola-hook.exe` resta intero; nessun riconoscimento degli alias 8.3 (potrebbero essere di altri) (costo: senza nome corto per la cartella si ricade sulla forma exec, già previsto).
  - Commit senza la riga `Claude-Session`, solo `Co-Authored-By` (costo nullo).
  - Task 5: due minori del Task 3 entrano nel Task 5: il canale dell'attesa cade prima di scrivere la risposta (altrimenti «Inviata» per un testo perso) e `sessioni_finte` non si ferma 30 minuti a ogni `Stop` (costo: poche righe in `tubo.rs` fuori dall'elenco dei file).
  - Task 6: spegnere «Rispondi dall'isola» annulla le attese aperte (costo: chi spegne perde un'attesa aperta, che è ciò che sta chiedendo).
  - Task 7: la parola chiave conta anche in fondo a un identificatore (`authToken=`, `clientSecret:`, `x-api-key:`) (costo: qualche `myToken: 3` mostrato come [nascosto]).
  - Task 7: dall'analisi automatica, oscurati anche gli operatori `==`, `=>`, `:=`, la parola dopo `Bearer`/`Basic`/`Token` e i valori fra virgolette con la barra rovesciata (costo: qualche valore innocuo nascosto in più).
  - Task 7: un ultimo giro di indurimento dell'oscuramento, poi chiuso: è un filtro euristico, altre segnalazioni vanno alla revisione finale (costo: un giro in più; qualche forma rara resta in chiaro).
  - Task 8: «Copia richiesta» copia dalla copia in memoria della vista aperta, mai da una rilettura del file (costo nullo; la vista non si aggiorna da sola con uno `Stop` arrivato mentre è aperta).
  - Revisione finale, I1: una notifica (`idle_prompt` o altre) non chiude lo stato dopo l'Invio né sposta il riferimento dei 60 s (costo: un «Claude non ha ripreso» di troppo in un caso limite).
  - Revisione finale: il minore M3 del Task 5 era in realtà I1 (costo nullo: riclassificazione).
  - Revisione finale, I1 precisato: `agent_needs_input` ed `elicitation_dialog` arrivati dopo l'Invio contano come ripresa (costo: con una domanda vecchia arrivata in ritardo manca l'avviso «non ha ripreso»).
  - Revisione finale, m5: resta D13, un `SessionEnd` più vecchio dello `Stop` non annulla l'attesa (costo: un'attesa senza riga fino alla scadenza, 1798 s, invisibile).
  - Revisione finale, N1: il CHANGELOG e il commento che dicevano «lo stato si chiude al controllo dei 60 s» si correggono nel commit di chiusura (costo nullo).
  - Revisione finale, N2: solo `agent_needs_input` ed `elicitation_dialog` contano come ripresa; `permission_prompt` no, perché è sempre preceduto da `PermissionRequest`, che è un evento di lavoro (costo: nessun effetto osservabile oggi).
  - Revisione finale, N3: un'asserzione ripetuta in `domanda_nuova_dopo_l_invio_conta_come_ripresa` resta, è innocua (costo nullo).
  - Lo scostamento da spec D17/P14 si annota qui e la spec non si riscrive (costo: spec e codice divergono finché Paolo non decide).
- **Scelte degli implementatori accettate** (dai rapporti dei task):
  - `assistente.json`: i campi di `ConfigModalita`, `ConfigCorsa` e `ConfigOggi` restano rigidi (una voce storta si scarta intera, come in G2/G3); al cambio di giorno i conteggi del guardiano si azzerano col loro `extra`; la corsa di una modalità sconosciuta resta finché non ne parte una di qui.
  - Un `EventoConDati` con dati vuoti si rifiuta (una sola forma per lo stesso contenuto).
  - «Rispondi a Claude dall'isola» sta in fondo alla sezione Agenti delle Impostazioni; il pulsante del dettaglio resta «Apri l'ultimo terminale» (il piano diceva «Terminale ↗»).
  - La bozza nella casella si svuota quando la casella passa a un'altra attesa; resta passando a righe senza casella e durante un permesso.
  - Con la casella il dettaglio della riga mostra solo nome e pulsante del terminale.
  - Una «Risposta dall'isola» lunga conta come richiesta tagliata (`troncato` con `>=`): al più si nasconde un prefisso corto in fondo.
  - I file di un lavoro si mostrano in ordine alfabetico, non nell'ordine in cui sono stati toccati.
  - Il dettaglio di un lavoro riusa quello delle sessioni: richiesta su una riga con ellissi, intera con «Copia richiesta».
  - Dopo un `idle_prompt` la sessione resta «ti aspetta» anche al controllo dei 60 s; la nota «Questa risposta non serve più: Claude è già ripartito.» resta finché arriva un evento di lavoro, un nuovo `Stop` o la sessione sparisce.

## H2 — Regole degli avvisi per tipo (codice fino a f52651e)

### Da provare
- [ ] **Suono con la notifica e senza.** Con «Suoni» acceso e il suono su un tipo «Pillola e Windows», suona il toast; su un tipo «Solo pillola», suona `PlaySoundW`. Che `Notification.Default` con `SND_ALIAS` suoni davvero; se non suona, si passa a `SystemAsterisk` (vedi «Da decidere», punto 3).
- [ ] Volume a zero e audio muto: nessun suono.
- [ ] Il cursore «suoni di sistema» del mixer di Windows governa il suono senza toast (`SND_SYSTEM`).
- [ ] Dieci avvisi di fila: un suono solo.
- [ ] Centro notifiche e schermata di blocco con «Testo nella notifica: Solo la fonte»: si legge solo «isola» e il nome del tipo («Claude ti aspetta»), niente di riservato.
- [ ] **Focus**:
  - con «Anche durante il Focus» su «Claude ti aspetta», l'avviso passa;
  - con il Focus più il Non disturbare manuale passa solo il permesso;
  - in quel caso «Focus finito» compare in pillola ma **muto**: è coerente con §3.5, D7 e D8, ma va visto (Task 4);
  - i servizi passano davvero «solo il Focus» al ponte: nessun test automatico lo prova nei quattro punti di `servizi.rs` (Task 3).
- [ ] Una notifica soppressa dal Non disturbare di Windows: Windows la tiene nel Centro notifiche.
- [ ] **«Prova» di ogni tipo.**
  - Permesso: nessun «Consenti».
  - Il toast della prova del Permesso è **identico** a quello di un permesso vero con «Solo la fonte» («isola», «Permesso di Claude»), anche con «Testo nella notifica: Completo»: la prova non mostra la differenza fra le due scelte (Task 6).
  - La prova del Permesso è un bloccante: come un permesso vero chiude il velo del guardiano e fa uscire dalla ritirata.
  - La prova del Permesso sparisce da sola dopo 30 s, ma il suo dettaglio dice «Archivialo quando vuoi» (revisione finale, m3).
  - Focus finito: solo il fatto in pillola, per 30 s.
- [ ] «Niente» su «Cuffie scariche» e su «Batteria quasi scarica»: nessun toast ripetuto.
- [ ] **Una voce di stato nata nascosta non ricompare** quando si toglie «Niente» (revisione finale, m2). Con «Niente» su «Casa irraggiungibile», «Collegamento con Claude, informazioni» o «Batteria quasi scarica», la voce che dura (token rifiutato, Claude da aggiornare, batteria al 9 %) entra nascosta. Riportando il tipo su una scelta visibile, resta invisibile finché la condizione non cessa e torna, o fino al riavvio. Guardare se dà fastidio (vedi «Da decidere», punto 7).
- [ ] **«Focus finito» senza suono al rientro dalla sospensione.** Se la corsa è finita a PC sospeso e la chiude un'azione (`esegui`, o `ruota`) prima del controllo dei 5 s, «Focus finito» non suona: è la lettera di D11 («un'azione è un gesto di Paolo»), ma va visto (Task 4).
- [ ] Tastiera ed Esc nella sezione Avvisi: Tab entra nella riga aperta, Esc chiude la riga e rimette il fuoco sul «›», poi chiude la finestra.
- [ ] Narrator:
  - sulle righe: «nome, riassunto». L'etichetta è composta in Slint e non in Rust: se si sente due volte, serve un campo composto in Rust (Task 5);
  - su «›» e su «Prova».
- [ ] Nessuna `winmm.dll` caricata finché non suona nulla (elenco dei moduli del processo); dopo il primo suono, solo da System32.

### Da sapere
- Due prove, o due avvisi con suono, entro 10 s danno un suono solo (D16).
- «Solo Coda» col suono acceso suona (revisione finale, m6). La spec dice che «Solo Coda» tiene in silenzio, ma parla della predefinita; chi accende il suono su un tipo «Solo Coda» lo sente.
- «Prova» su un tipo «Niente» non dà alcun riscontro (revisione finale, m7): la prova ha l'esito della regola, cioè niente. La voce di prova entra nascosta e sparisce alla prova successiva dello stesso tipo.
- Il riassunto del Permesso dice «· Windows» anche con «Notifiche di Windows» spento (revisione finale, m5): la regola del tipo dice Windows, l'interruttore generale lo spegne (D12).
- `esito` promette la pillola ferma anche a una voce di tipo Permesso non bloccante, ma la pillola ferma la dà il livello Bloccante (revisione finale, m4). Oggi nessuna voce è così: il permesso vero e la sua prova sono bloccanti.
- Un solo fatto di prova alla volta: la prova di «Focus finito» entro 30 s da quella di «Claude ha finito» sostituisce il fatto della prima. «Archivia» su `prova.claude-finito` toglie la voce dalla Coda, ma il fatto resta in pillola per i suoi 30 s (Task 6).
- A riposo (Claude collegato, nessuna sessione): H2 di serie +0,01 MB e +0,0006 % di CPU rispetto a `6230b25` (soglia +0,2 MB rispettata); con «Suoni» acceso e il suono su «Claude ti aspetta» nessuna differenza misurabile; `winmm.dll` mai caricata a riposo.

### Da decidere
1. **Il Non disturbare di isola deve trattenere anche le notifiche di Windows?** Oggi no (D7): con «Solo Claude ti disturba» la pillola resta quieta, ma una notifica di Home Assistant o una «Claude ti aspetta» arriva lo stesso fra le notifiche di Windows. Se sì, le trattiene `esito` per i tipi che non passano.
2. **«Claude ti aspetta» durante il Focus**: di serie resta ferma come prima (spec §10.5), benché la modalità si chiami «Solo Claude ti disturba». La si accende di serie?
3. **Il suono senza notifica**: `Notification.Default` (lo stesso dei toast) se la chiave c'è e al test suona; altrimenti `SystemAsterisk`, l'alias documentato.
4. **«Cuffie scariche»**: l'interruttore in Isola («Avvisa quando le cuffie Bluetooth sono scariche») e la regola nella sezione Avvisi fanno quasi la stessa cosa. Si toglie l'interruttore e resta solo la regola («Niente» = mai)?
5. **Batteria in due tipi** (D4) invece di uno come nella tabella della spec: va bene, o un tipo solo con la regola dell'attenzione anche al 20 %?
6. **Permesso: la notifica di Windows si spegne solo con l'interruttore generale** (D12). Serve anche «Solo pillola» per i soli permessi?
7. **Togliere «Niente» fa ricomparire le voci di stato già in corso?** (m2). Oggi no. Se sì, in `cambia_avviso` si rifà solo `nascosta` per le voci presenti del tipo cambiato: compaiono in Coda e nel puntino, mai pillola larga, toast o suono.

### Decisioni prese a nome di Paolo (da confermare)
- **D1–D20 del piano** `docs/superpowers/plans/2026-12-25-assistente-h2-avvisi-per-tipo.md` («Decisioni del piano»). **D1 si scosta dalla lettera della spec §3.5**: il tipo esplicito sta accanto alla voce (`attenzione::Accanto`, tenuto da `Attese`), non in un campo `tipo` di `Voce`, per tenere intatto il test protetto `con_moduli::test::voce_bloccante`.
- **Scelte della spec §10 che riguardano H2**:
  - (5) regole per tipo con le predefinite uguali a prima, anche «Claude ti aspetta» ferma durante il Focus; «Niente» vuol dire nemmeno nella Coda, distinto da «Solo Coda»; Agenda col titolo nella notifica di serie; al più un suono ogni 10 s;
  - **C4**: tipi divisi dove i comportamenti differivano (Spesa API e Spesa API insolita; Collegamento per livello); l'arbitro passa da `passa: Option<&str>` all'insieme dei tipi ammessi, test dei permessi intatti; voci nuove col tipo esplicito, mai dal prefisso; nessun tipo di attenzione «Solo Coda» di serie.
- **P1–P22 del pre-flight** (`.superpowers/sdd/2026-12-25-assistente-h2-avvisi-per-tipo/preflight.md`), accettate tutte come scritte: correzioni del piano contro il codice vero, clippy 1.101 e la spec.
- **Domande del Task 5, oggi decise così**:
  - l'interruttore delle cuffie in Isola e il tipo «Cuffie scariche» restano tutti e due (D18; vedi «Da decidere», punto 4);
  - con «Dove: Niente» la riga aperta offre ancora gli interruttori «Suono» e «Anche durante il Focus», che non fanno nulla. Il riassunto invece dice solo «Niente» (revisione finale, m1, corretto in `f52651e`). Si nascondono anche gli interruttori?
- **Decisioni del controllore durante i task** (forma breve; tra parentesi il costo se è sbagliata). Righe «parked» nel registro di H2: nessuna.
  - La base del piano (`f4cf370`) diventa l'ultimo commit di H1-bis dopo la sua revisione (costo nullo).
  - P1–P22 accettate tutte; ogni task riceve le sue (costo: rilavoro in revisione).
  - P1: la BASE di H2 per la revisione finale e le misure è l'ultimo commit di H1-bis, `6230b25`; il Task 1 parte solo con H1-bis chiuso (costo: attesa).
  - P2: `togli_segreti` copre anche `avvisi.extra` e l'`extra` di ogni regola, con test (costo nullo).
  - Task 3: una voce che scende di livello non allarga mai la pillola (costo: con «Solo pillola» sul tipo più basso, il calo non si vede in pillola e resta in Coda).
  - Task 3: i tipi ammessi col Non disturbare si leggono dalle regole di adesso, così una regola cambiata vale subito (costo: una voce già in attesa passa appena si accende «Anche durante il Focus», che è l'intento).
  - Task 3: `metti_voce_tipo_alle` nasce nel Task 4; la difesa «bloccante mai nascosto» resta; il Task 5 ricalcola la pillola dopo ogni cambio di regola (costo: una riga in più in `Attese::metti_con`).
  - Task 5: lo script dei permessi avrebbe saltato stringhe e commenti, se il revisore avesse confermato che rileva ancora un cambio vero; non lo rilevava (usciva sempre con 0), e la decisione è stata superata dalla seguente (costo nullo: il test segnalato era identico).
  - Task 5: lo script resta l'originale, col solo conteggio delle graffe sostituito da `fine_corpo` (codice d'uscita e messaggi invariati) (costo nullo; con un cambio vero dà ancora 2 BLOCCANTE ed exit 1).
  - Task 6: un permesso vero toglie la prova del Permesso, e la prova di un bloccante si toglie da sola dopo 30 s (costo: la prova del Permesso dura al più 30 s).
  - Task 7: la BASE delle misure è `6230b25` e non `68d8444` come diceva il brief (costo nullo: stesso codice di H1 più H1-bis).
- **Scelte degli implementatori accettate** (dai rapporti dei task):
  - Task 4: winmm e l'alias stanno nello stesso `OnceLock` (`Pronto`), e l'alias è un nome statico, perché con `SND_ASYNC` la doc non garantisce che il nome venga copiato.
  - Task 6: fra i bloccanti, la prova di un tipo viene dopo gli altri in `Attese::ordinate`, così Coda, pannello e Panoramica mostrano prima il permesso vero.
  - Task 6: il fatto di prova ha il resto «avviso di prova», che si vede in pillola accanto a «Prova · <nome>» e lo legge Narrator (il brief dava solo il nome).

### H1-bis — segreti nello storico e nella configurazione (codice fino a 6230b25)
**Da provare o da decidere** (rimandati dalla revisione; righe «minor (deferred)» e «parked» del registro `.superpowers/sdd/2026-12-25-h1-bis-segreti/progress.md`):
- [ ] Falsi positivi dello schema isolato su percorsi, versioni e modelli: `Token gpt-4o-mini`, `Basic HTTP/1.1` (R2).
- [ ] Un URL IPv6 `http://[::1]:8080/a@b` esce rovinato (R3).
- [ ] Restano in chiaro `Bearer "abcdef123456"` (R4) e un gettone di sole lettere (R5).
- [ ] La prosa dopo un'opzione si nasconde: `--password è deprecato` perde «è» (R6, lettera del brief). **Da decidere**.
- [ ] `chiavi_segrete_mai_scritte` non copre `claude.ultimoSetteGiorni` (R7).
- [ ] Il CHANGELOG diceva «sotto i 10 ms» (R8; la frase è stata poi corretta con i tempi misurati).
- [ ] `curl -u utente:password` resta in chiaro (fuori perimetro).
- [ ] *parked*, M1: un URL `https://u:p"q@h` a cavallo del taglio lascia `u:p` in chiaro. Si tiene la scelta dell'implementatore, coerente con D21: un pezzo non spezzato sotto la lunghezza minima resta in chiaro (costo: un caso raro, nessuna regressione su `68d8444`).
- [ ] *parked*, M2: il ripiego a +128 caratteri senza spazi può spezzare una chiave `sk-` generica. Servono 128 caratteri senza spazi dopo il 400° più un grosso pezzo nascosto prima, e il fuzz non lo produce.

**Decisioni del controllore** (tra parentesi il costo se è sbagliata):
- Dopo il giro sui rilievi automatici SG-d, SG-e e SG-f l'oscuramento si chiude: altri rilievi vanno al test finale o alla fetta successiva (costo: qualche forma rara resta in chiaro nello storico locale).
- N2: `oscura` riceve al più `MASSIMO_RICHIESTA` caratteri in ogni chiamante, perché se ne tengono comunque 240 (costo nullo: il resto non si salva).
- N4/SG-g: il taglio interno di `oscura` cade al primo spazio dopo il 400° carattere, al più 128 caratteri dopo, così un segreto a cavallo non si spezza (costo: circa 1 ms).

**Scelte dell'implementatore accettate**:
- `notifRegistration` della v2 si toglie **intera** (con `webhookId` e `pushSecret`, ma anche `deviceName` e `port`, che la v3 non usa): una lista piatta di chiavi non può togliere solo i segreti annidati.
- In un testo tagliato, `…http://ha.lan:81` diventa `http://ha.lan:[nascosto]`: porta e password tagliata non si distinguono, e si nasconde (lettera del brief, la scelta più sicura).
- `--password --verbose`: un valore che comincia con `--` è l'opzione successiva e non si nasconde (una password che comincia con `--` resterebbe in chiaro).
- La parola dopo `--password`, `--token` e simili si nasconde anche quando è prosa (`usa --token per…` perde «per»): è la lettera del brief.
- La regola del gettone dopo `Bearer`, `Basic` o `Token`: almeno 8 caratteri dell'alfabeto `b64token` e un segno di gettone (una cifra, `=` come riempimento finale, `+`, o due gobbe minuscola-maiuscola). Restano falsi positivi come «Basic JavaScriptCore» o «Token v1.2.3.45», e in chiaro `Bearer abcdefghijklmnop`.
- `_` nell'alfabeto del gettone, che il brief non elencava: RFC 6750 lo comprende e i gettoni base64url lo usano. Senza, il resto del gettone resterebbe in chiaro.
