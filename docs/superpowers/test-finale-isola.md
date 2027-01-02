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

## H3 — Account Google, Agenda e Mail (codice fino a 5b79f00)

### Da provare

**A. Il primo collegamento a Google** (una volta sola, circa 20 minuti; si fa nell'ordine). I nomi delle pagine di Google cambiano spesso e non sono stati provati sulla console vera: se una voce non c'è, cercare quella più simile e annotarlo.
- [ ] 1. In isola aprire Impostazioni › Account Google. Atteso: la guida in tre passi, «1 · File del client» con «Nessuno…», «2 · Account» con «Prima scegli il file del client.» e «Collega Google» spento. Tenere la finestra aperta.
- [ ] 2. Nel browser aprire `console.cloud.google.com` con l'account da collegare e creare un progetto nuovo (nome a piacere, per esempio «isola»). Controllare in alto che sia quello scelto.
- [ ] 3. Menu › «API e servizi» › «Libreria»: cercare **Google Calendar API** e premere «Abilita»; poi lo stesso con **Gmail API**. Se se ne dimentica una, il collegamento riesce ma isola dirà «Google rifiuta».
- [ ] 4. Menu › «Piattaforma di autenticazione Google» (o «Schermata di consenso OAuth»): premere «Inizia», mettere nome dell'app e indirizzo di contatto, scegliere il pubblico **«Esterno»**, finire.
- [ ] 5. Pagina «Pubblico» › «Utenti di test» › «Aggiungi utenti»: mettere **il proprio indirizzo** e salvare. Senza, Google blocca il consenso.
- [ ] 6. Pagina «Accesso ai dati» › «Aggiungi o rimuovi ambiti»: scegliere questi cinque, poi salvare. Annotare come Google classifica i due del Calendario (sensibili o no): sulle pagine ufficiali non si è trovato.
  - `openid`
  - `email` (può comparire come `…/auth/userinfo.email`)
  - `https://www.googleapis.com/auth/calendar.events.readonly`
  - `https://www.googleapis.com/auth/calendar.calendarlist.readonly`
  - `https://www.googleapis.com/auth/gmail.labels`
- [ ] 7. Pagina «Client» › «Crea client» › tipo **«App desktop»** › «Crea»: scaricare **subito** il file JSON, perché dopo Google non mostra più il segreto. Il file non va messo in un repository né in una cartella condivisa.
- [ ] 8. In isola «Scegli il file del client…» e scegliere quel file. Guardare se la finestra di scelta si apre **davanti o dietro** alle Impostazioni. Atteso: «Scelto», la guida sparisce, «Collega Google» si accende. Se isola rifiuta un file appena scaricato, annotare la frase: è un difetto.
- [ ] 9. «Collega Google». Atteso: si apre il browser e isola dice «In attesa del browser…». La **finestra del firewall di Windows non deve comparire**, né ora né dopo.
- [ ] 10. Nel browser: scegliere l'account; all'avviso «app non verificata» andare avanti («Continua», oppure «Avanzate» e poi il nome dell'app); lasciare **spuntate tutte le caselle**; «Continua». Google scriverà che isola può vedere e modificare le etichette di Gmail: è atteso.
- [ ] 11. Atteso nel browser: «Google ha risposto. Torna a isola…». In isola: «Collegato.» e il proprio indirizzo con «Agenda ✓ · Mail ✓». Annotare **data e ora**. Ora il file JSON scaricato si può cancellare o mettere al sicuro.
- [ ] 12. Entro pochi secondi le carte Agenda e Mail in Panoramica hanno i dati veri.
- [ ] 13. **Togliere la scadenza di 7 giorni**: pagina «Pubblico» › «Pubblica app» › conferma; lo stato diventa «In produzione». La verifica di Google non serve. Se il pulsante è spento (è capitato ad altri), annotarlo e andare avanti: isola funziona, ma si ricollega ogni 7 giorni.
- [ ] 14. Subito dopo **ricollegarsi una volta**, perché l'accesso preso «in prova» scade lo stesso: «Scollega», aspettare «Scollegato.», poi «Collega Google». Annotare di nuovo la data.
- [ ] 15. **Dopo più di 7 giorni** da quella data: Agenda e Mail si aggiornano ancora e «Ricollega Google» non è comparso.

**B. Agenda**
- [ ] La pagina Agenda ha gli stessi impegni di Google Calendar per oggi e i 5 giorni dopo, dai soli calendari accesi. Se è vuota ma gli impegni ci sono, è un difetto da annotare (un elenco che Google non manda vale «vuoto»).
- [ ] Creare un impegno fra 20 minuti, chiudere e riaprire il pannello dopo più di 2 minuti: compare in carta e pagina. Aprendolo dalla carta e dalla riga si va in Google Calendar **sull'account giusto**.
- [ ] 10 minuti prima: pillola larga «Tra 10 min · …», notifica di Windows, voce nella Coda; poi la pillola tiene l'impegno fino alla fine. **Un avviso solo.**
- [ ] Spostare un impegno già avvisato: dopo la lettura la voce vecchia sparisce e alla nuova ora l'avviso torna. Cancellarne uno: sparisce da carta, pagina e Coda.
- [ ] Impegno in corso da più di 10 minuti e nient'altro in programma: la carta dice «Niente in agenda» mentre la pillola lo mostra ancora (vedi «Da decidere», 5).
- [ ] Sospendere il PC per più di 2 minuti e riprendere: i dati si rileggono da soli, nessun avviso doppio.
- [ ] Con Claude al lavoro e un impegno vicino la pillola mostra Claude (D15); l'avviso arriva lo stesso.

**C. Mail**
- [ ] Il numero grande è quello delle **conversazioni** non lette nella Posta in arrivo di Gmail.
- [ ] Confrontare anche Principale, Aggiornamenti e Promozioni, su Gmail e nella carta. Guardare se la riga corta, per esempio «Principale 2 · altre 3», si capisce.
- [ ] Archiviare in Gmail una mail **non letta** di Principale e aspettare la lettura dopo (2 minuti): il totale scende. Se Principale non scende, le categorie contano anche le archiviate; allora la carta può mostrare solo il totale.
- [ ] Spegnere le categorie in Gmail (o usare un account senza): la carta mostra il totale senza categorie, e l'avviso dice «Nella Posta in arrivo.».
- [ ] Farsi mandare una mail: entro 2 minuti «1 nuova mail» per 5 secondi in pillola, senza suono né notifica di Windows.
- [ ] «Apri Gmail» da carta e avviso apre Gmail **sull'account giusto**, anche con più account nel browser.

**D. Schermo bloccato** (Win+L)
- [ ] Bloccare per 5 minuti e farsi mandare una mail: al ritorno la pillola la annuncia solo dopo lo sblocco. A schermo bloccato isola non chiede nulla a Gmail.
- [ ] Con un impegno fra 12 minuti, bloccare e aspettare: guardare **che cosa mostra la notifica** sulla schermata di blocco. Se il titolo non deve vedersi, Impostazioni › Avvisi › «Impegno tra poco» › «Testo nella notifica: Solo la fonte», e riprovare (vedi «Da decidere», 6).

**E. Permessi, account e scollegamento**
- [ ] «Scollega», poi «Collega Google» **togliendo la casella della Mail** nel consenso: l'Agenda funziona, la carta Mail dice «Autorizza la Mail ›» e la sezione spiega che cosa manca. Spegnendo il modulo Mail la frase sparisce. Poi «Ricollega» con tutte le caselle.
- [ ] Contare le schermate di Google a un «Ricollega» e vedere se propone già l'account di prima.
- [ ] **Cambio di account**, se ce n'è un secondo (va aggiunto agli utenti di test se l'app è ancora «in prova»): «Scollega», poi collegare l'altro. I dati di prima spariscono subito e quelli nuovi sono dell'account nuovo. Su `myaccount.google.com`, fra le app collegate, il primo account non ha più isola.
- [ ] «Scollega»: chiede conferma, le carte si svuotano, compare «Scollegato.». Su `myaccount.google.com` isola non c'è più. Il file del client resta «Scelto»: per ricollegarsi basta «Collega Google».
- [ ] Facoltativo: spegnere una delle due API nel progetto e aspettare qualche minuto. La carta dice «Google rifiuta» / «Vedi cosa fare ›» e la sezione dice quale API controllare. Riaccenderla.
- [ ] Facoltativo: collegarsi con un account che non è fra gli utenti di test (solo «in prova»). Google blocca nel browser; in isola si preme «Annulla».

**F. Impostazioni che non si leggono** (con una **cartella di prova**: le impostazioni vere non si toccano). Chiudere prima l'isola in uso. In PowerShell, con il percorso dell'exe di prova al posto di `<exe>`; qui le notifiche escono a nome «Windows PowerShell», è normale:
```powershell
$env:ITSYHOME_ASSISTENTE_DIR = "$env:TEMP\isola-prova"
New-Item -ItemType Directory -Force $env:ITSYHOME_ASSISTENTE_DIR | Out-Null
$file = "$env:ITSYHOME_ASSISTENTE_DIR\assistente.json"
```
- [ ] **«Impostazioni non lette».**
  ```powershell
  Set-Content $file '{}'
  $blocco = [IO.File]::Open($file, 'Open', 'Read', 'None')
  & '<exe>'
  ```
  Atteso: in pillola, nella Coda e in una notifica «Impostazioni non lette»; in Impostazioni › Informazioni la frase intera; «Collega Google» e «Connetti» si fermano con la stessa frase. Uscire da isola, poi `$blocco.Close()` e `Get-Content $file`: deve esserci ancora `{}`.
- [ ] **«Impostazioni rovinate».**
  ```powershell
  Set-Content $file 'non sono impostazioni'
  & '<exe>'
  ```
  Atteso: «Impostazioni rovinate» in pillola, Coda e notifica, e il file `assistente.json.rotto` nella cartella. Uscire e riaprire con `& '<exe>'`: la voce non torna.
- [ ] Alla fine uscire da isola, `Remove-Item -Recurse $env:ITSYHOME_ASSISTENTE_DIR`, chiudere quella finestra di PowerShell e riaprire isola come al solito.

**G. Narrator e aspetto**
- [ ] Narrator (Ctrl+Win+Invio) in Account Google: legge da solo «Collegato.», «Scollegato.» e gli avvisi sugli accessi rimasti.
- [ ] Narrator su carta Mail («5 da leggere…», con tutte le categorie), carta Agenda, righe della pagina («…, oggi, dalle 15:00 alle 16:00, in corso, …») e voci della Coda.
- [ ] Tastiera nella pagina Agenda: ↑/↓ saltano i nomi dei giorni, Invio apre l'impegno.
- [ ] Impostazioni alla larghezza minima: nessun testo tagliato in Account Google (l'altezza minima della finestra è salita da 420 a 470).
- [ ] Pillola larga con un titolo di impegno lungo: si accorcia senza rovinare la pillola.
- [ ] Leggere le frasi della sezione, delle carte e della pagina: le hanno scritte gli esecutori. L'elenco è in fondo a `.superpowers/sdd/2026-12-26-assistente-h3-agenda-mail-google/task-7-report.md`; dopo sono cambiate «Vedi cosa fare ›», «isola non riesce più a usare l'accesso a Google…» e le due «Google rifiuta la lettura…» della sezione.

**H. Il costo col Google vero**
- [ ] Isola collegata, pannello chiuso, PC usato normalmente per 10 minuti: in Gestione attività la CPU di isola resta a 0 % salvo un attimo ogni 2 minuti. Le misure qui sotto usano un Google finto senza cifratura, quindi il costo della connessione vera si vede solo qui.
- [ ] Se il PC ha un antivirus che ispeziona il traffico HTTPS: Agenda e Mail si leggono lo stesso.

### Da sapere
- **Quando serve ricollegarsi**: dopo un cambio di password dell'account Google, dopo 6 mesi senza uso, se si toglie l'accesso da Google, e ogni 7 giorni finché l'app è «in prova». isola lo dice con «Ricollega Google».
- **La pubblicazione «In produzione» toglie i 7 giorni, ma poi serve ricollegarsi una volta** (passi 13 e 14).
- Il segreto del client nel file JSON per Google non è confidenziale nelle app da PC (H3-10): la difesa vera è il codice usa e getta di ogni collegamento (PKCE). isola lo tiene comunque cifrato.
- Con Claude al lavoro la pillola mostra Claude, non l'impegno (D15). Un secondo avviso dello stesso modulo entro 10 minuti va nella Coda e, per gli impegni, nelle notifiche, ma non riallarga la pillola.
- **Le notifiche degli impegni restano nel Centro notifiche di Windows** col titolo, anche dopo «Scollega» (M3): lì isola non può toglierle. Con «Solo la fonte» il titolo non ci va.
- **Dopo «Scollega» aspettare «Scollegato.» prima di chiudere isola** (M5): se si chiude a metà, l'accesso sul PC non c'è più ma può restare su Google, e l'avviso si perde. Nel dubbio si controlla su `myaccount.google.com`.
- **`SSL_CERT_FILE` e `SSL_CERT_DIR`** (M2): se un altro strumento ha impostato una di queste variabili, isola usa quei certificati al posto di quelli di Windows. Se sono sbagliati, Agenda e Mail dicono «Non raggiungo Google» senza altri segni.
- **Con «Impostazioni non lette» in quella sessione non si può collegare nulla**, né Google né la casa: isola non tocca gli accessi per non rovinarli. Si chiude e si riapre isola.
- Le letture: Agenda ogni 15 minuti, Mail ogni 2 (ogni 10 se il PC è fermo da 10), più all'apertura del pannello se i dati hanno più di 2 minuti. Dopo un errore si riprova sempre più di rado; «Riprova» legge subito.
- Un calendario che Google nega o non trova si salta: gli altri si leggono e la pagina lo dice in fondo.
- isola non può leggere le mail: chiede a Google solo quattro numeri, e nel programma non esiste nessuna chiamata che cambi etichette o impegni.
- **Prima di H3, stesso ramo:**
  - **Build più leggera** (`93f7c86`): tolto da Slint il motore grafico femtovg, mai usato. Rende poco: `assistente.exe` passa da 32,76 a 32,28 milioni di byte (−0,48, cioè −1,5 %) e la finestra di gestione da 19,65 a 19,16 (−0,49). Con H3 `assistente.exe` torna a 33,07. Le compilazioni di sviluppo occupano meno disco. Nulla cambia a vista: se la grafica di isola o della finestra di gestione appare diversa, è un difetto.
  - **Le impostazioni non si perdono più** (Task 4b, `8e01783`, `7fa4a3f`, `e31a623`): prima, se `assistente.json` c'era ma per un attimo non si leggeva, isola ripartiva da zero e lo sovrascriveva. È un difetto che c'era già prima di H3.
- **A riposo, rispetto a prima di H3** (`2f00f88`):
  - senza account Google nessun costo: −0,15 MB, dentro la differenza fra un avvio e l'altro;
  - con l'account collegato (Google finto) **la soglia di +0,2 MB è superata**: +0,61 MB nel primo minuto, da +0,76 a +1,09 MB in media su 10 minuti. In una prova di 24 minuti oscilla e finisce a +0,68 MB, senza una crescita continua; su ore non è misurata. Il grosso arriva al primo tentativo di collegarsi, anche senza ricevere dati. Il Google finto non usa la connessione cifrata: col Google vero può costare di più, si guarda in questo test;
  - CPU 0,003 %, molto sotto lo 0,05 %.

### Da decidere
1. **Il permesso della Mail si chiama «Vedere e modificare le etichette».** È il più piccolo che dà i numeri: gli altri permettono di leggere messaggi o intestazioni. isola le legge e basta. Va bene, o si rinuncia alla Mail? (Si è proceduto col permesso.)
2. **Ordine di Agenda e Mail**: oggi in fondo, dopo Collegamenti (D10). Salgono?
3. **Minuti dell'avviso**: 10 di serie (0, 5, 10 o 15 in Account Google).
4. **Precedenza in pillola** (D15): un impegno vicino deve passare davanti a Claude al lavoro, al Focus e alla musica?
5. **Impegno in corso da più di 10 minuti** (D14): la carta passa al prossimo o dice «Niente in agenda». Meglio tenerlo fino alla fine, come la pillola?
6. **Titolo dell'impegno nella notifica di Windows**: oggi intero, come da spec. Meglio «Solo la fonte» di serie per gli impegni?
7. **«Principale 2 · altre 3»** quando le categorie non ci stanno o non fanno il totale: si capisce, o basta «da leggere»?
8. **Mail a zero** (UX 9): oggi «Nessuna» / «da leggere»; proposta «Tutto letto» / «Posta in arrivo».
9. **Età dei dati** (UX 10): «Non raggiungo Google · 12 min fa» sembra l'ora del guasto; proposta «· impegni letti 12 min fa», anche quando è da ricollegare.
10. **Pallino «in corso»** (UX 11): per 10 minuti lo stesso impegno è «in corso» nella riga e «prossimo» in testata; proposta «· in corso dalle 15:00».
11. **La memoria con Google collegato**: circa +0,6–1,1 MB invece di +0,2. Si accetta, come già per la Musica (+0,54) e per il «Non disturbare» (+0,44)? Allungare il passo delle letture non la toglie, perché nasce già alla prima; per scendere bisognerebbe probabilmente cambiare il modo di collegarsi a Google (non provato).

### Decisioni prese a nome di Paolo (da confermare)
- **D1–D21 del piano** `docs/superpowers/plans/2026-12-26-assistente-h3-agenda-mail-google.md`:
  - D1: ogni segreto cifrato porta un'impronta; se non torna isola lo dà per rovinato, mai un valore sbagliato. In più un'impronta esterna, perché Windows ignora alcuni byte (costo: 32 byte).
  - D2: vale anche un file del client senza segreto.
  - D3: «Scollega» cancella prima sul PC, poi revoca su Google; il file del client resta.
  - D4: collegare, scollegare o cambiare file annulla ciò che era in corso; i risultati vecchi si buttano.
  - D5: l'accesso breve di Google sta solo in memoria, uno nuovo per collegamento.
  - D6: se nel consenso si toglie una casella, quel modulo non legge e la sezione lo dice.
  - D7: il file si sceglie con la finestra normale di Windows, senza programmi in più.
  - D8: «Account Google» è una sezione sua, dopo Agenti, solo su Windows.
  - D9: prima del collegamento la sezione spiega il permesso sulle etichette; nell'attesa il pulsante è «Annulla».
  - D10: Agenda e Mail in fondo all'ordine: la Panoramica di prima non si sposta.
  - D11: le letture usano il controllo ogni 5 secondi che c'era già, senza sveglie nuove; al ritorno dalla sospensione si rilegge.
  - D12: una lettura alla volta; dopo gli errori si riprova sempre più di rado.
  - D13: al più 200 impegni; esclusi annullati, rifiutati e «luogo di lavoro».
  - D14: la carta tiene un impegno iniziato 10 minuti, la pillola fino alla fine.
  - D15: in pillola l'Agenda segue l'ordine dei moduli, quindi dopo Agenti, Focus e Musica.
  - D16: un avviso per impegno; se si sposta è nuovo, se si cancella sparisce; la voce se ne va all'inizio dell'impegno.
  - D17: il primo numero della Mail non avvisa; poi si contano le arrivate da quando si è aperto Gmail da isola o archiviato l'avviso.
  - D18: gli avvisi nuovi hanno fonti loro (Google, Agenda, Mail).
  - D19: i link non viaggiano fra le schermate e si ricontrollano al clic: solo Google Calendar e Gmail.
  - D20: scostamento dalla spec §1.5: due tipi vecchi che portano un titolo restano stampabili; un test controlla che nessun file di H3 stampi contenuti.
  - D21: «schermo bloccato» lo dice Windows; vale anche per il salvaschermo.
- **Scelte della spec §10 che riguardano H3**: (1) segreti nuovi cifrati con Windows, un file per segreto, non nel portachiavi; (6) client Google preso dal file JSON e non dentro il programma, permessi minimi in sola lettura, conversazioni non lette, Mail ogni 2 o 10 minuti, Agenda ogni 15, avviso 10 minuti prima; (7) solo Windows.
- **Decisioni del controllore durante i task** (tra parentesi il costo se è sbagliata):
  - Un accesso salvato che non si legge non si cancella: si chiede di ricollegare e si sostituisce solo a collegamento riuscito (costo: un file inutile resta sul PC fino ad allora).
  - Un segreto oltre 8 KB non si salva (costo nullo: quelli di Google sono molto più corti).
  - Un elenco che Google non manda vale «vuoto» (costo: un'agenda vuota per sbaglio; si vede nella prova B).
  - Un errore di Google durante il consenso chiude subito l'attesa, senza aspettare 5 minuti (costo nullo).
  - Del file del client si accettano solo tre indirizzi noti di Google, uno dei quali scritto a memoria; isola comunque non li usa (costo: un file buono rifiutato; si vede al passo 8).
  - Un accesso arrivato ma scartato si prova a revocarlo (costo: una chiamata in un caso raro).
  - Cambiando account si revoca quello di prima, ma solo se è di certo un altro (costo: nel dubbio il permesso vecchio resta su Google, e la sezione lo dice).
  - «Archivia» invece di «Ho capito» sull'avviso «Ricollega Google», come tutti gli altri (costo: una parola).
  - La finestra di scelta del file non è legata alle Impostazioni, per non rischiare di bloccare isola (costo: può aprirsi dietro; passo 8).
  - Impostazioni perse, più file del client scelto di nuovo, più riavvio prima di ricollegarsi: l'accesso vecchio si cancella in silenzio (costo: resta su Google finché non lo si toglie; caso raro).
  - Il difetto delle impostazioni sovrascritte si corregge in H3 (chiesto da Paolo).
  - A impostazioni non lette nessun accesso si può cambiare (costo: in quella sessione non si collega nulla).
  - Anche il file rovinato si dice, con una voce sua (costo: una voce in più).
  - «Ricollega Google» nasce per accesso scaduto, client rifiutato, accesso mancante o illeggibile (illeggibile: solo alla seconda volta di fila); mai per un errore di rete (costo: una voce in più).
  - Un calendario negato o sparito si salta e gli altri si mostrano (costo: la voce di un suo impegno già avvisato sparisce).
  - Da ricollegare, gli impegni già letti restano fino a mezzanotte e il pulsante dice «Ricollega» (costo: per qualche ora dati non aggiornati).
  - Un limite di richieste finito vale «riprova più tardi», non «negato» (costo nullo).
  - La notifica di un impegno porta il titolo intero (costo: si può leggere a schermo bloccato; vedi «Da decidere», 6).
  - Spento e riacceso, il modulo Agenda riparte da «Leggo gli impegni» (costo nullo).
  - Ricollegando lo stesso account numeri e avviso della Mail restano; con un altro si azzera tutto (costo nullo).
  - Se una categoria supera il totale la carta non mostra categorie (costo: meno dettaglio; Narrator le dice tutte).
  - Se l'ultima lettura della Mail non è riuscita, aprire Gmail fa contare dal numero dopo (costo: una mail arrivata in quel momento non si annuncia).
  - Dalla revisione d'uso si sono fatti i punti 1–8 e 12–15; 9, 10 e 11 cambiano lo schizzo approvato e li decide Paolo (costo: pochi testi).
  - «Google rifiuta» non dà la causa per certa, e senza numeri la carta della Mail porta ad Account Google (costo nullo).
  - Le istruzioni per togliere un accesso rimasto non danno un percorso preciso, perché le pagine di Google cambiano (costo: Paolo deve cercare la voce).
  - La lettura TLS con le variabili `SSL_CERT_*` resta com'è (costo: vedi «Da sapere»).
  - Il motore grafico tolto e le compilazioni leggere stanno prima della base di H3 (confermato da Paolo il 26/12).
- **Scelte degli implementatori accettate** (dai rapporti dei task):
  - In una cartella di prova col Google finto nessun link si apre e «Collega» si ferma.
  - «Prossimo» in testata segue la carta; il conto di oggi ha solo gli impegni non finiti.
  - La carta della Mail mostra una categoria intera o niente, mai un numero tagliato.
  - Se parte delle mail nuove si legge altrove, l'avviso scende di numero senza farsi notare di nuovo.
  - Da ricollegare, la carta della Mail non mostra i numeri vecchi.
  - Nelle Impostazioni i titoli lunghi delle righe con una scelta vanno a capo: vale in tutte le sezioni.

## H4 — Aggiornamento firmato e giro di benvenuto (codice fino a 29fd173)

In breve: isola ora sa aggiornarsi da sola, ma solo con file firmati da una chiave che **non esiste ancora**. Finché non la si crea, l'aggiornamento è spento. In più c'è un giro di benvenuto al primo avvio.

L'ordine conta: A, B, C e D si provano **senza chiave**. Poi si leggono le decisioni 1–3 di «Da decidere». Solo dopo si creano la chiave (E) e il primo rilascio (F), e si prova l'aggiornamento vero (G e H).

### Da provare

**Prima di tutto: compilare i programmi nuovi.** Quelli che oggi stanno in `target\release` sono di prima di H4 e il giro non ce l'hanno. Uscire da ogni isola e chiudere tutte le sessioni di Claude Code, anche negli editor. Poi, in PowerShell, dalla cartella del repository:
```powershell
New-Item -ItemType Directory -Force "$env:USERPROFILE\isola-di-prima" | Out-Null
Copy-Item .\target\release\assistente.exe, .\target\release\isola-hook.exe, .\target\release\itsyhome-gestione.exe "$env:USERPROFILE\isola-di-prima"
cargo build --release --workspace --locked
```
- La copia in `isola-di-prima` serve solo per tornare indietro: se la versione nuova non va, uscire da isola e rimettere i tre file in `target\release`. A test finito si cancella.
- Se `cargo` dice che un file è in uso o che l'accesso è negato, chiudere da Gestione attività `assistente.exe`, `isola-hook.exe` e `itsyhome-gestione.exe` e ripetere solo l'ultima riga. **Non avviare isola finché non finisce senza errori**: i tre programmi devono essere della stessa compilazione.

**A. Il giro di benvenuto** (con una cartella di prova: le impostazioni vere non si toccano). Chiudere prima l'isola in uso. In PowerShell, dalla cartella del repository:
```powershell
$env:ITSYHOME_ASSISTENTE_DIR = "$env:TEMP\isola-prova"
New-Item -ItemType Directory -Force "$env:ITSYHOME_ASSISTENTE_DIR\claude-finto" | Out-Null
.\target\release\assistente.exe
```
In prova il giro non parte da solo, e l'avvio con Windows si scrive in una chiave di prova del registro.
- [ ] 1. Aprire il pannello, menu «⋯» › «Giro di benvenuto». Atteso: «Ciao, sono isola.», l'anello su «Comincia».
- [ ] 2. Andare avanti e indietro nei cinque passi: saluto, «Collega Claude Code», «Moduli», «Scorciatoie», «Fatto. Clicca la pillola quando vuoi.». «Salta il giro» c'è in tutti tranne l'ultimo; anche Esc salta.
- [ ] 3. Doppio clic veloce su «Comincia» e «Avanti», con il mouse vero: si avanza di **un passo solo**.
- [ ] 4. Al passo di Claude premere «Vedi cosa scrivo». Atteso: si aprono le Impostazioni sul collegamento, con l'anteprima. Chiuderle, una volta senza confermare e una dopo aver confermato: il giro torna allo stesso passo, davanti e con la tastiera attiva. (In prova il file di Claude è finto e sta nella cartella `claude-finto`. Senza quella cartella il passo dice che Claude Code non c'è.)
- [ ] 5. Al passo «Moduli» spegnere e riaccendere un modulo: cambia davvero in Panoramica.
- [ ] 6. Al passo «Scorciatoie» lo stato è quello vero. Per vederne una occupata, tenere aperta un'altra app che usa la stessa combinazione.
- [ ] 7. Cliccare un'altra finestra durante il giro: il pannello resta. Rifarlo con le Impostazioni aperte: il pannello **non** deve restare sopra a coprirle.
- [ ] 8. Col giro aperto, scegliere di nuovo «Giro di benvenuto» dall'icona nella barra (si accende in Impostazioni › Sistema): il pannello riprende la tastiera, allo stesso passo.
- [ ] 9. Ultimo passo: «Inizia». Il giro si chiude. Impostazioni › Informazioni › «Rifai il giro» lo riapre dall'inizio.
- [ ] 10. Tutto da tastiera (Tab, Invio, Spazio) e con Narrator (Ctrl+Win+Invio): a **ogni** passo si devono sentire titolo e testo, una volta sola.
- [ ] 11. Aspetto con la scala di Windows a 125, 150 e 200 %, spostando isola su un altro monitor, e bloccando e sbloccando lo schermo a metà giro: nessun testo tagliato, il giro resta al suo passo. Le foto fatte finora sono solo a scala 100 %.
- [ ] 12. Chi si ferma qui: uscire da isola e, nella stessa finestra di PowerShell, `Remove-Item -Recurse $env:ITSYHOME_ASSISTENTE_DIR`. Se c'è, togliere anche la chiave di prova del registro: `Remove-Item -Recurse HKCU:\Software\ItsyHomeProva`.

**B. Un permesso di Claude durante il giro** (è una prova di sicurezza: farla con calma). Qui servono le impostazioni vere e Claude già collegato. Claude Code parla solo con l'isola che sta nella **stessa cartella** dell'`isola-hook.exe` scritto nel suo file di impostazioni, oggi `target\release`: per questo i programmi nuovi si sono compilati lì, e non in un'altra cartella. Uscire dall'isola di prova e chiudere le finestre di PowerShell usate in A. Poi, in una finestra nuova, dalla cartella del repository:
```powershell
.\target\release\assistente.exe
```
Se compare «Collegamento Claude da aggiornare»: Impostazioni › Agenti › «Aggiorna il collegamento». Poi aprire una sessione **nuova** di Claude Code.
- [ ] 1. Aprire il giro da «⋯». In un terminale far chiedere a Claude Code un permesso. Atteso: il giro lascia il posto al permesso, con l'anello su **«Nega»**.
- [ ] 2. Deciderlo. Atteso: il giro torna da solo allo stesso passo, e per un attimo i pulsanti sono spenti.
- [ ] 3. Rifarlo tenendo **premuto Spazio**, e poi Invio, su un pulsante del giro mentre arriva il permesso. Atteso: il permesso **non** viene negato né concesso da quel tasto.
- [ ] 4. Con due permessi insieme: il giro torna solo dopo l'ultimo.
- [ ] 5. Le azioni «Tieni premuto» (garage, cancello), anche da tastiera: tenendo Spazio 4 secondi partono come prima.
- [ ] 6. Se per queste prove si è avviata, con le impostazioni vere, un'isola di un'altra cartella: alla fine riaprire quella di sempre. L'avvio con Windows si sposta sull'ultima copia avviata, e così torna al suo posto. Se in quella copia si è aggiornato il collegamento con Claude, rifarlo da quella di sempre.

**C. Il primo avvio da zero** (serve un utente di Windows nuovo: Impostazioni di Windows › Account › Altri utenti). È l'unico modo di vederlo senza toccare le proprie impostazioni.
- [ ] 1. Entrare con l'utente nuovo. Copiare i tre programmi (`assistente.exe`, `isola-hook.exe`, `itsyhome-gestione.exe`) in `%LOCALAPPDATA%\Programs\isola\` e avviare `assistente.exe`. Atteso: il pannello si apre da solo sul saluto.
- [ ] 2. Chiudere isola a metà giro e riavviarla: il giro riparte dal saluto.
- [ ] 3. Arrivare in fondo e premere «Inizia» con «Avvia isola con Windows» acceso. Uscire dall'utente e rientrare: isola parte da sola, senza giro.
- [ ] 4. Facoltativo, con ItsyHome v2 configurata in quell'utente: chiudere isola, togliere `%APPDATA%\itsyhome\assistente` e riavviarla. Atteso: ambienti e dispositivi della v2 ci sono, e il giro parte lo stesso.
- [ ] 5. Facoltativo, **import non riuscito**: chiudere isola, togliere di nuovo quella cartella, poi in PowerShell tenere bloccato il file della v2 e avviare isola:
  ```powershell
  $v2 = [IO.File]::Open("$env:APPDATA\com.itsyhome.app\itsyhome-config.json", 'Open', 'Read', 'None')
  & "$env:LOCALAPPDATA\Programs\isola\assistente.exe"
  ```
  Atteso: il giro **non** parte. Uscire da isola senza cambiare nulla, `$v2.Close()`, riavviarla: ora ci sono i dati della v2 e il giro parte.
- [ ] 6. Alla fine uscire da quell'utente e, dal proprio, toglierlo: Impostazioni di Windows › Account › Altri utenti › «Rimuovi». Se ne vanno anche i suoi file.

**D. Aggiornamenti, ancora senza chiave**
- [ ] 1. Con i programmi nuovi e le proprie impostazioni (come in B), Impostazioni › Informazioni › «Aggiornamenti». Atteso: «Gli aggiornamenti automatici non sono ancora attivi.» e nessun pulsante. In `%LOCALAPPDATA%\itsyhome\assistente\data` non c'è `aggiornamento.json`.
- [ ] 2. Impostazioni › Avvisi: ci sono «Aggiornamento pronto» e «Aggiornamento non riuscito», con «Prova» che funziona.
- [ ] 3. **Il controllo, con un GitHub finto.** Chiudere l'isola in uso. In una finestra di PowerShell incollare questo: risponde sempre «nessun rilascio» e scrive ogni richiesta che riceve.
  ```powershell
  $server = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback, 18777)
  $server.Start()
  try { while ($true) {
    if (-not $server.Pending()) { Start-Sleep -Milliseconds 200; continue }
    $c = $server.AcceptTcpClient(); $f = $c.GetStream()
    $r = [IO.StreamReader]::new($f); $riga = $r.ReadLine(); while ($r.ReadLine()) { }
    "$(Get-Date -Format HH:mm:ss)  $riga"
    $b = [Text.Encoding]::ASCII.GetBytes("HTTP/1.1 200 OK`r`nContent-Type: application/json`r`nContent-Length: 2`r`nConnection: close`r`n`r`n[]")
    $f.Write($b, 0, $b.Length); $c.Close()
  } } finally { $server.Stop() }
  ```
  In una **seconda** finestra, dalla cartella del repository:
  ```powershell
  $env:ITSYHOME_ASSISTENTE_DIR = "$env:TEMP\isola-prova"
  $env:ITSYHOME_AGGIORNAMENTO_FINTO = 'http://127.0.0.1:18777'
  New-Item -ItemType Directory -Force $env:ITSYHOME_ASSISTENTE_DIR | Out-Null
  .\target\release\assistente.exe
  ```
  Atteso: dopo circa un minuto **una sola** richiesta, che comincia con `GET /repos/paolobets/itsyhome-windows/releases`. In Informazioni «isola è aggiornata.» e «Ultimo controllo alle …».
- [ ] 4. Dopo almeno un minuto «Controlla ora»: arriva una seconda richiesta e l'ora cambia (si vedono solo ore e minuti).
- [ ] 5. Fermare il server con Ctrl+C e premere «Controlla ora». Atteso: «Non riesco a raggiungere GitHub. Riprovo più tardi.».
- [ ] 6. Alla fine uscire da isola; nella **seconda** finestra `Remove-Item -Recurse $env:ITSYHOME_ASSISTENTE_DIR`; chiudere le due finestre e riaprire isola come al solito. La chiave di prova del registro, se c'è, si toglie con `Remove-Item -Recurse HKCU:\Software\ItsyHomeProva`.

**E. La chiave di firma.** Prima leggere «Da decidere», 1–3. Le istruzioni complete sono in `docs/RILASCIO.md`; nei comandi qui sotto `isola-firma` è il programma compilato al passo 1. Si lavora dalla cartella del repository.
- [ ] 1. Compilare lo strumento:
  ```powershell
  cargo build --release --locked -p firma-rilascio --target-dir "$env:TEMP\isola-firma-build"
  Set-Alias isola-firma "$env:TEMP\isola-firma-build\release\isola-firma.exe"
  ```
  La seconda riga va ripetuta in ogni finestra nuova.
- [ ] 2. **Provare la console con una chiave finta**, prima in Windows Terminal e poi nella console classica (da Win+R: `conhost.exe powershell.exe`; lì ripetere la riga `Set-Alias`): `isola-firma genera-chiave --file "$env:TEMP\prova.cifrata"`. Guardare che:
  - scrivendo la frase non si veda niente, nemmeno asterischi;
  - con due frasi diverse non nasca nessun file;
  - una frase con una lettera accentata, o più corta di 16 caratteri, sia rifiutata;
  - con Ctrl+C alla prima domanda, e poi alla seconda, il programma finisca, il file non nasca, e nella stessa finestra quello che si scrive si veda di nuovo;
  - lo stesso con Ctrl+Interr (Ctrl+Pausa);
  - con due frasi uguali il file nasca, e una seconda volta il programma si rifiuti di sovrascriverlo.
- [ ] 3. Cancellare `prova.cifrata`. La riga che ha stampato **non** va incollata da nessuna parte.
- [ ] 4. **La chiave vera, una volta sola**: `isola-firma genera-chiave`. Frase di almeno 16 caratteri, senza accenti, mai usata altrove.
- [ ] 5. Copiare `%APPDATA%\isola-firma\chiave.cifrata` su una chiavetta USB e tenerla in un altro posto. Conservare la frase, separata dal file. Senza uno dei due non si firma più niente.
- [ ] 6. Incollare la riga stampata in `crates/aggiornamento/src/chiavi.rs`, al posto di quella che comincia con `pub const CHIAVI`, e fare un commit. Nel repository entra **solo** questa riga, mai il file della chiave.

**F. Il primo rilascio, la 3.0.0**
- [ ] 1. Controllare la versione in `crates/assistente/Cargo.toml`: è già `3.0.0`. Per i rilasci dopo va cambiata lì **e** in `Cargo.lock`, e serve una sezione nuova nel `CHANGELOG.md`.
- [ ] 2. Controllare che le dipendenze non abbiano vulnerabilità note: qui non si è fatto, perché serve la rete.
- [ ] 3. **Scrivere nel `CHANGELOG.md` la sezione `## [3.0.0] - AAAA-MM-GG`**: oggi non c'è apposta. Subito sotto il titolo un capoverso di testo semplice, al più 500 caratteri: è quello che isola mostra. Poi poche righe per chi installa (in tutto al più 20.000 caratteri). `[Unreleased]` resta dov'è e non si rinomina.
- [ ] 4. Commit e push, poi aspettare su GitHub che «v3 build» sia verde su quel commit.
- [ ] 5. Ricompilare `isola-firma` da quel commit (E, passo 1).
- [ ] 6. Provare prima `isola-firma rilascia 3.0.0` **con la rete staccata**: si deve fermare e spiegarlo, senza lasciare il tag `v3.0.0` (`git tag -l v3.0.0` non scrive niente).
- [ ] 7. Con la rete: `isola-firma rilascia 3.0.0`. Servono 6 GB liberi e circa un quarto d'ora. Prima della frase mostra versione, commit e note: leggerle. Atteso alla fine: una **bozza** su GitHub.
- [ ] 8. Guardare la bozza. **Non premere «Publish release» sul sito.** Scaricare lo zip e provarlo su un altro PC (gruppo H, passi 1 e 2).
- [ ] 9. `isola-firma pubblica 3.0.0` e riscrivere la versione quando la chiede. Atteso: pubblicata, e «Latest» resta la v2.1.2.
- [ ] 10. Su GitHub «verifica rilascio» deve essere verde. Può non partire da solo, perché quel controllo sta solo sul ramo `v3-assistente`: in quel caso `isola-firma verifica v3.0.0`.
- [ ] 11. Installare la 3.0.0 dallo zip in `%LOCALAPPDATA%\Programs\isola\`, seguendo il `LEGGIMI.txt`. Prima uscire dall'isola di sempre. Atteso in Informazioni: «isola è aggiornata.» dopo circa un minuto.
- [ ] 12. **Collegare Claude Code all'isola installata**: Impostazioni › Agenti › «Aggiorna il collegamento», poi aprire una sessione nuova di Claude Code. Senza, i permessi non arrivano: Claude cerca ancora l'isola di `target\release`. Provare con un permesso.
- [ ] 13. Facoltativo, la copia di sviluppo: uscire dall'isola installata (se è aperta si apre lei), ricompilare `target\release` come in B e avviare quella. Atteso in Informazioni: «Copia di sviluppo: si aggiorna solo quella installata.». Uscire e riaprire l'installata, che rimette a posto l'avvio con Windows. Qui **non** aggiornare il collegamento con Claude.

**G. L'aggiornamento vero** (servono **altri tre rilasci**: 3.0.1, 3.0.2 e 3.0.3). Ognuno si fa come in F, è pubblico e chiede circa un quarto d'ora più l'attesa di GitHub; può contenere anche solo una piccola correzione. Prima deve essere fatto il passo F12. Con **Bitdefender acceso**: non aggiungere eccezioni; se blocca o toglie un file, fermarsi e annotare quale.
- [ ] 1. Con la 3.0.0 installata e aperta, pubblicare la 3.0.1 e premere «Controlla ora». Atteso: «Scarico la 3.0.1…», poi «3.0.1 è pronta», un avviso «isola 3.0.1 è pronta», e le note in Informazioni.
- [ ] 2. Con una sessione di Claude Code aperta (così `isola-hook.exe` è in uso) e un permesso in attesa. Atteso: al posto di «Installa» si legge «Installa quando Claude non aspetta», e non si può premere.
- [ ] 3. Con una risposta aperta a Claude (Claude ha finito e la casella aspetta): «Installa» chiede conferma e avverte che le risposte aperte si chiudono.
- [ ] 4. «Installa». Atteso: isola si chiude e riparte da sola come 3.0.1 in pochi secondi. **Nessun messaggio dice che è riuscito**: si vede dalla versione in Informazioni.
- [ ] 5. Controllare che dopo funzionino ancora: l'avvio con Windows (riavviare il PC), Claude Code (un permesso arriva in isola), le impostazioni di prima. Annotare avvisi di SmartScreen o Bitdefender.
- [ ] 6. **Tornare indietro**: Informazioni › «Torna alla 3.0.0». Atteso: la conferma avverte «Perdi le correzioni arrivate dopo, anche di sicurezza.», poi isola riparte come 3.0.0. Isola non ripropone la 3.0.1 da sola: dice «La 3.0.1 è stata saltata: aspetto la prossima.».
- [ ] 7. Da lì «Torna alla 3.0.1» e poi ancora «Torna alla 3.0.0»: deve funzionare tutte e due le volte.
- [ ] 8. **Una versione che non parte.** Serve una versione nuova pronta (la 3.0.2). Per prudenza copiare prima sul desktop `%APPDATA%\itsyhome\assistente\config\assistente.json`. A isola aperta, bloccare le impostazioni da PowerShell e poi premere «Installa»:
  ```powershell
  $blocco = [IO.File]::Open("$env:APPDATA\itsyhome\assistente\config\assistente.json", 'Open', 'Read', 'None')
  ```
  Lasciare aperta quella finestra: chiudendola il file si libera. La versione nuova non riesce a leggere le impostazioni e non può dirsi sana. Per circa 90 secondi **si vede la 3.0.2**, con «Impostazioni non lette»: non toccare niente finché non torna quella di prima. Se si preme «Esci» in quel momento, isola la considera buona e la prova non vale. Atteso, entro circa due minuti: torna la versione di prima, con «L'aggiornamento a 3.0.2 non è partito: sei tornato alla …» (e «Impostazioni non lette», perché il file è ancora bloccato). Poi uscire, `$blocco.Close()`, riaprire isola: le impostazioni ci sono tutte e isola non ritenta da sola. «Riprova» compare in Informazioni dopo il primo controllo, circa un minuto, o con «Controlla ora». Se le impostazioni non tornassero: uscire, rimettere la copia al suo posto e riaprire. Alla fine cancellare la copia dal desktop.
- [ ] 9. «Riprova»: controlla di nuovo e, quando dice che è pronta, premere «Installa». Questa volta resta la 3.0.2.
- [ ] 10. Con la 3.0.3 pronta, riavviare Windows **senza** «Esci». Atteso: si riapre la 3.0.2 e ripropone la 3.0.3, senza riscaricarla.
- [ ] 11. Poi «Esci». Atteso: isola si chiude e nessun file cambia. Riaprirla: si aggiorna da sola e si apre già come 3.0.3, con qualche secondo in più.
- [ ] 12. Finiti i rilasci, togliere lo strumento compilato: `Remove-Item -Recurse "$env:TEMP\isola-firma-build"`.

**H. Un PC pulito** (o una macchina virtuale), senza strumenti di sviluppo
- [ ] 1. Scaricare lo zip dal browser, scompattarlo e avviare `assistente.exe`. Annotare che cosa dice SmartScreen; la strada è «Ulteriori informazioni» › «Esegui comunque».
- [ ] 2. Se Windows dice che manca `VCRUNTIME140.dll` o `MSVCP140.dll`, è il caso previsto dal `LEGGIMI.txt`: installare il pacchetto di Microsoft e riprovare. Annotarlo: serve per «Da decidere», 3.
- [ ] 3. Seguire «TOGLIERE» del `LEGGIMI.txt`: alla fine non resta niente in avvio automatico, e il file di Claude non ha più voci di isola.

### Da sapere
**Aggiornamenti**
- **Oggi sono spenti**: senza chiave isola non chiede niente a GitHub. Con la chiave controlla un minuto dopo l'avvio e poi ogni 4 ore; scarica da sola, ma installa solo quando lo si chiede, o all'avvio dopo un «Esci». Spegnendo il PC senza «Esci» la versione pronta resta lì e viene riproposta.
- **Se il PC si spegne nel momento sbagliato** isola può non ripartire da sola: nell'istante in cui si scambia `assistente.exe`, o nei 90 secondi di prova se la versione nuova è rotta. Rimedio: rimettere i file dallo zip. Le impostazioni non si perdono.
- **Ritirare un rilascio da GitHub non basta**: si fermano solo le isole aperte, al controllo dopo. Il rimedio è pubblicare subito una versione più alta.
- **Se si rinomina il repository** gli aggiornamenti si fermano: servirebbe reinstallare a mano una versione col nome nuovo.
- **Non c'è un modo di annullare la chiave a distanza.** Se la rubano, vedi `docs/RILASCIO.md` e «Da decidere», 1.
- Chi riuscisse a entrare nell'account GitHub non può far installare file suoi a isola, ma può nascondere le versioni nuove o riproporre una vecchia versione firmata a chi ne ha una ancora più vecchia. Lo zip scaricato **a mano** non lo controlla nessuno, salvo `isola-firma verifica`.
- La cartella di isola non deve essere modificabile da altri utenti del PC.
- Isola accetta gli aggiornamenti che si possono raggiungere dalla propria versione. Se la più alta non è valida prova quelle sotto. Se la più alta chiede un passaggio intermedio, propone prima quello. In tutto ne guarda al più tre.
- Un aggiornamento normale che fallisce fa sparire «Torna alla …». Se si perdono i file della versione di prima, gli aggiornamenti si fermano finché non si reinstalla.
- Se non si riesce a sostituire i file (per esempio l'antivirus li tiene) il tentativo si ripete dopo ogni «Esci», con un avviso ogni volta.
- «Esci» con una versione pronta non cambia nessun file. È all'avvio dopo che isola fa lo scambio: intanto il programma vecchio può restare acceso, senza finestre, fino a 90 secondi, per controllare che il nuovo parta. Dopo un guasto l'avvio può durare qualche secondo in più.
- In un caso raro (la versione nuova non si lascia chiudere) per poco possono esserci due isole.
- «Esci» nei primi 20 secondi della versione nuova vale come «funziona».
- Gli avvisi di aggiornamento non riuscito occupano un posto solo: il più recente sostituisce il precedente.

**Giro di benvenuto**
- Parte da solo solo su un'installazione nuova. Chi usa già isola lo trova nel «⋯» e in Informazioni.
- Se l'import dalla v2 non riesce il giro aspetta, così isola può ritentare l'import. Due casi rari lo impediscono: un avviso di cuffie scariche o di spesa insolita, che salvano le impostazioni da soli.
- Il passo «Moduli» è pieno con quattro moduli: quando arriverà Documenti (H5) va ridisegnato.

**Sviluppo**
- Le prove che sostituiscono programmi veri girano solo su GitHub; su questo PC si saltano. **Mai provati dal vivo**: `rilascia`, `pubblica`, la verifica automatica su GitHub, lo scambio con l'antivirus acceso.
- Il compilatore di questo PC è la versione 1.100.0 e il repository non la fissa. Non lanciare `rustup update` senza motivo: qui la 1.101 non si è installata, e l'antivirus ha un'eccezione sulla cartella di rustup.
- Il codice per collegarsi in modo cifrato è in tre copie uguali: una correzione va ripetuta tre volte, finché non si unisce (dopo H5).
- A ogni aggiornamento della libreria `ring` va riguardata la cancellazione della chiave dalla memoria (`crates/firma-rilascio/src/chiave.rs`). Alcune copie interne delle librerie non si possono cancellare.
- Quando cambia Skia, `rilascia` si ferma finché non si aggiorna l'impronta: come fare è in `docs/RILASCIO.md`.
- Restano aperti, per affidabilità e non per sicurezza: i programmi avviati da `cargo` che possono continuare a tempo scaduto; una `CARGO_HOME` non valida scoperta tardi; la prova su Skia che non vede un cambio di sole funzioni; una copia buona dei file di prima che in un caso raro non si usa; una prova dell'antivirus con tempi stretti.

**Quanto pesa a riposo**, rispetto a prima di H4 (`bdddd11`; soglie: +0,2 MB di memoria, 0,05 % di CPU):
- **Finché non c'è la chiave, come oggi: +0,07 MB**, dentro la differenza fra un avvio e l'altro.
- **Con gli aggiornamenti attivi la soglia della memoria è superata**: dopo il primo controllo +0,36 MB in media (da +0,16 a +0,52), e in un solo confronto più lungo, di 9 minuti, circa +0,75 MB, senza crescita continua. Su ore non è misurata. Costa quasi lo stesso anche se il server non risponde: nasce col primo tentativo di collegarsi, come per Google. Il server finto non usa la connessione cifrata: con GitHub vero può costare di più.
- CPU in media sotto lo 0,005 % in tutti e tre i casi.
- `assistente.exe` passa da 33,07 a 33,93 milioni di byte (+2,6 %); gli altri due programmi non cambiano.

### Da decidere
1. **Il rilascio d'emergenza: deciso il 29/12/2026, costruito.** Se qualcuno ruba la chiave, `isola-firma` sa firmare con la vecchia **una sola versione esatta**, scritta in `passaggio.rs` (di norma vuoto); isola non ne sa niente. I passi sono in `docs/RILASCIO.md`, «Se la chiave è rubata». Provato solo con chiavi e GitHub finti.
2. **«Latest» su GitHub** resta la v2.1.2 (serve a chi usa ItsyHome v2). Quando passa alla 3.x? Basta aggiungere `--rendi-latest` a `pubblica`.
3. **I file di Microsoft che possono mancare** (runtime Visual C++). Oggi il `LEGGIMI.txt` dice di installarli. L'alternativa è metterli dentro isola: più comodo per chi installa, ma tocca anche Skia, può ingrandire il programma e va provato su un PC pulito.
4. **Il nome «Avvia isola con Windows»**: ora è uguale nel giro, nelle Impostazioni e nel `LEGGIMI.txt`. Va bene?
5. **Il giro che aspetta** se l'import dalla v2 non riesce: va bene, o deve partire lo stesso e rinunciare all'import?
6. **Nessun messaggio dopo un aggiornamento riuscito.** Serve un «Ora sei alla 3.0.1»?
7. **La frase segreta senza accenti**: più facile da riscrivere ovunque, un po' meno libera. Va bene?
8. **Le novità mostrate da isola** sono il primo capoverso della sezione del CHANGELOG, al più 500 caratteri. Bastano?
9. **Da quale versione si può saltare**: oggi da qualunque, dalla 3.0.0 in su. Si alza solo se un giorno servirà un passaggio intermedio: chi è indietro si vedrà proporre prima il passaggio e poi la nuova. La versione di passaggio deve restare pubblicata, se no isola dice di scaricare la nuova a mano. Va bene?
10. **La memoria con gli aggiornamenti attivi**: circa +0,4–0,75 MB invece di +0,2. Si accetta, come già per Google? Controllare più di rado non la toglie, perché nasce al primo controllo. Il codice non è stato cambiato.

### Decisioni prese a nome di Paolo (da confermare)
- **D1–D17 del piano** (tra parentesi il costo se è sbagliata):
  - D1: la firma si controlla con `ring`, che c'era già, invece che con una libreria nuova (costo: si cambia una funzione; il formato è lo stesso).
  - D2: un solo codice per isola, `isola-firma` e GitHub, con dentro le chiavi pubbliche; la chiave privata la conosce solo lo strumento (costo: un pezzo di progetto in più).
  - D3: finché non c'è la chiave l'elenco è vuoto e l'aggiornamento è spento; nessuna chiave di prova nel programma (costo: l'aggiornamento vero si prova solo dopo).
  - D4: i nomi dei file sono quelli veri: `isola-hook.exe`, `itsyhome-gestione.exe`, `assistente.exe` (costo nullo).
  - D5: versioni solo `X.Y.Z`, con tag `v3.X.Y`; gli altri si ignorano. isola è la 3.0.0 (costo: niente versioni «beta»).
  - D6: gli indirizzi li costruisce isola, e segue solo tre siti di GitHub (costo: se GitHub ne cambia uno, gli aggiornamenti si fermano finché non si corregge).
  - D7: il controllo usa il giro da 5 secondi che c'era già: dopo 60 secondi, poi ogni 4 ore, 30 minuti dopo un errore (costo: un avviso può arrivare 4 ore dopo).
  - D8: lo scambio dei file si fa a finestre chiuse, con la stessa strada per «Installa», per l'avvio dopo un «Esci» e per il ritorno (costo: isola sparisce per qualche secondo).
  - D9: `assistente.exe` si cambia per ultimo e prima si annota che cosa si sta facendo (costo: resta scoperto un istante, vedi «Da sapere»).
  - D10: «Esci» durante la prova vale «funziona» (costo: una versione rotta da cui si esce subito resta).
  - D11: una copia dentro una cartella di compilazione non si aggiorna mai (costo: quella di `target\release` si ricompila a mano).
  - D12: un file vecchio ancora in uso si mette da parte e si riprova a toglierlo a ogni avvio (costo: un po' di disco per qualche giorno).
  - D13: la frase si legge con le funzioni di Windows e lo zip lo fa il `tar.exe` di Windows, senza librerie nuove (costo: `isola-firma` funziona solo su Windows).
  - D14: prima una bozza, poi il tag, poi la pubblicazione, senza toccare «Latest» (costo: una parte non è documentata da GitHub e si vede al primo rilascio).
  - D15: «Note» apre Informazioni; con risposte aperte a Claude anche «Installa» porta lì (costo: un clic in più).
  - D16: due tipi di avviso, «Aggiornamento pronto» e «Aggiornamento non riuscito», solo su Windows (costo nullo).
  - D17: il giro parte da solo solo se non c'era nessuna impostazione, mai in prova; interrotto, riparte dal saluto (costo: chi usa già isola lo deve aprire da sé).
- **Decisioni del controllore durante i task** (tutte le righe «Ruling» del registro; tra parentesi il costo se è sbagliata):
  - *Formato e scaricamento*
    - D1–D17 accettate come nel piano (costo: quello di ognuna).
    - Un file oltre misura e gli indirizzi nelle note corretti subito; della data si controlla solo la forma, perché si mostra soltanto (costo nullo).
    - Lo spazio libero sul disco lo misura il crate comune (costo nullo).
    - Se cade la rete i file già buoni restano; un file non valido non fa cancellare cartelle intere (costo nullo: più prudente del piano).
    - Repository rinominato = aggiornamenti fermi (costo: una versione da installare a mano).
    - Il codice della connessione cifrata resta in tre copie fino a dopo H5 (costo: ogni correzione si ripete tre volte).
    - I sei rilievi minori di quel giro corretti insieme al principale (costo nullo).
  - *Scambio dei file*
    - Tre aggiunte rispetto al piano per distinguere una ripresa non riuscita e conservare i campi sconosciuti (costo nullo).
    - Le prove con programmi veri solo su GitHub (costo: il verde di questo PC non le comprende).
    - Il ritorno alla versione di prima si può ripetere: vince la spec sul piano (costo: un campo in più nel file di stato).
    - Rilievi minori 4–11 corretti insieme (costo: più codice da rivedere in una volta).
    - Due altri minori nello stesso giro, e il programma dice sempre se la versione nuova è ancora aperta (costo: un campo).
    - Un rilievo sul file vecchio messo da parte era un difetto della prova, non del programma (costo nullo).
    - Una prova mancante e una sui file rimessi incompleti aggiunte nello stesso giro (costo nullo).
    - Un file-lucchetto impedisce due scambi insieme, anche con un doppio clic (costo: un file `.lock` in più).
    - Una copia di sviluppo non riprende, non installa e non prenota nulla (costo nullo).
  - *Versione in prova*
    - Quattro rilievi minori corretti col principale, perché potevano escludere una versione buona (costo: più codice da rivedere).
    - Se dopo 20 secondi la versione nuova non sta bene si riguarda ogni 5, fin quasi ai 90: un impedimento passeggero non la fa togliere (costo: un controllo in più, solo in prova).
    - L'ultimo esito si conserva dal task dopo (costo: nel frattempo il motivo si poteva perdere; nessun rilascio c'era).
    - Durante la prova si riprova anche ad aprire il canale con Claude (costo: un giro di correzioni in più).
    - L'ultimo esito si salva e si mostra una volta (costo: un campo in più).
    - In prova il GitHub finto passa da una strada sua, che non può installare (costo nullo).
  - *Avvisi e pagina*
    - Nove rilievi corretti in un giro solo prima di andare avanti (costo: un giro in più).
    - Una versione pronta che sparisce da GitHub si toglie anche da qui (costo: se torna, si riscarica).
    - La copia che non corrisponde al rilascio si segnala una volta per versione (costo nullo).
    - I rinviati di quel task nel primo commit del successivo (costo: un commit fuori tema).
  - *Chiave e rilascio*
    - Undici rilievi minori sulla chiave chiusi prima del rilascio (costo: una revisione più lunga).
    - Una frase con accenti è rifiutata, non solo sconsigliata (costo: meno libertà).
    - Il nome dell'utente di questo PC si toglie dai programmi, e `rilascia` si ferma se lo trova ancora (costo: compilazione da zero e un controllo in più).
    - Il runtime Visual C++ per ora è scritto nel `LEGGIMI.txt` (costo: chi non ce l'ha deve installarlo; vedi «Da decidere», 3).
    - L'impronta di Skia è scritta nel repository (costo: va aggiornata a ogni cambio di Skia).
    - Quattordici rilievi minori e il percorso dell'utente nello stesso giro (costo: più codice da rivedere).
    - Si controlla anche che Skia usata sia proprio quella dell'archivio (costo: un controllo sul registro della compilazione).
  - *Giro di benvenuto*
    - I testi seguono lo schizzo della spec, e il brief dove è più preciso; niente riga su «Riscrivi», che arriva con H5 (costo nullo).
    - Sette rilievi corretti in un giro, perché uno negava un permesso senza volerlo (costo: un giro in più).
    - Se l'import non riesce, «giro da fare» resta in memoria (costo: vedi «Da decidere», 5).
  - *Revisione finale*
    - Dieci rilievi in un'unica ondata: sono limiti che la prima versione installata si porterebbe dietro (costo: ondata più grande).
    - Nessun elenco di versioni revocate; la minima si controlla anche al momento di installare (costo: una versione ritirata si ferma solo con una più alta).
    - Il salvataggio del Focus che impediva di ritentare l'import si corregge, anche se c'era da prima (costo: due prove cambiate).
    - Resta il caso delle cuffie scariche dopo un import fallito (costo: lì l'import non si ritenta).
    - Un solo nome per l'avvio con Windows (costo: un'etichetta, reversibile).
    - Una versione non partita si ritenta solo con «Riprova» (costo: un pulsante in più).
    - I rinviati che non toccano la sicurezza restano aperti (costo: vedi «Da sapere», Sviluppo).
    - Gli ultimi tre rilievi corretti in testa al Task 9, con una revisione mirata (costo: un controllo in più).
    - Il rilascio d'emergenza: la versione di passaggio si firma **solo** con la chiave vecchia, non con una delle due (costo: con la chiave sbagliata `rilascia` si ferma e lo dice).
    - Un passaggio intermedio si propone da solo, corretto ora perché dopo il primo rilascio le copie installate non si correggono più (costo: qualche riga e una prova in più).
    - I rilievi sui testi di questa lista e di `docs/RILASCIO.md` corretti tutti insieme (costo nullo).
- **Scelte degli implementatori accettate** (dai rapporti dei task):
  - Limiti: 128 MB per i tre programmi insieme, 64 MB per lo zip.
  - Un campo ripetuto nell'elenco firmato lo rende non valido; dalle note si tolgono gli indirizzi web.
  - Se non si riesce a sapere quanto spazio c'è, si scarica lo stesso.
  - Se la versione nuova non si chiude, quella di prima riparte lo stesso: per poco due isole, mai nessuna.
  - Se i file scaricati risultano cambiati al momento di installare, non si tocca niente e lo si dice.
  - Impostazioni non lette o rovinate: la versione nuova non è considerata sana, e a mano non si installa.
  - Senza chiave si legge «non sono ancora attivi» anche nella copia di sviluppo.
  - Un ritorno non riuscito ha un titolo suo, perché quello dell'aggiornamento sarebbe falso.
  - Il file della chiave non si può creare dentro un repository git; se non si riesce a controllare, si rifiuta.
  - «La frase segreta è sbagliata, oppure il file della chiave è stato cambiato.»: lo strumento non può distinguere i due casi.
  - `verifica` su una cartella vuole anche lo zip, e non lo scompatta mai sul disco.
  - Il rilascio firmato dice anche da quale commit viene.
  - Una configurazione personale di `cargo` o di `curl` che cambierebbe la compilazione ferma `rilascia`.
  - Più permessi durante il giro: il giro torna dopo l'ultimo; al ritorno i gesti non valgono per 600 ms, Esc compreso.
  - Se Windows rifiuta l'avvio automatico il giro lo dice; un secondo «Inizia» lo chiude senza riprovare.
  - Il giro rifatto e saltato resta «completato»; l'ultimo passo non ha «Salta il giro».
  - Uno scaricamento non riuscito aspetta ogni volta il doppio, fino a un giorno; un riavvio azzera l'attesa.
  - Se cento rilasci non stanno in 1 MB, isola ne chiede venti.
  - Se il file firmato di un rilascio manca, isola passa a quello sotto e dice quale ha scartato.

---

## F6 — Scala (codice fino a `0ebf993`)

In breve: la Panoramica, la barra, le Impostazioni e il giro di benvenuto ora reggono più di otto moduli, così Documenti e Disco potranno entrare senza rifarli. Oggi si vedono: l'ordine dei moduli a scelta, Ctrl+0…6 e la quarta tessera dell'Orologio che si presta a chi ha qualcosa da dire.

### Da provare

**A. L'ordine dei moduli** (Impostazioni › Isola › «MODULI»)
- [ ] Spostare un modulo con le frecce «Su» e «Giù», poi con Alt+↑ e Alt+↓: la selezione segue il modulo e la riga resta in vista. In cima e in fondo una delle due frecce si spegne.
- [ ] L'ordine nuovo vale subito per carte, tessere, barra, ricerca e pillola, e resta dopo aver chiuso e riaperto isola.
- [ ] Spostare un modulo spento: resta spento.
- [ ] Con Narrator acceso: dopo ogni spostamento dice per esempio «Agenda, 3 di 8». L'annuncio viene da un testo invisibile, provato finora solo con le prove automatiche.
- [ ] Confrontare `assistente.json` prima e dopo (farne una copia): cambia solo `moduli`, e non si perde nessuna voce.

**B. Ctrl+0…6** (a pannello aperto)
- [ ] Ctrl+0 porta alla Panoramica; da Ctrl+1 a Ctrl+6 ai moduli nell'ordine della barra. Provare anche col tastierino e con Bloc Maiusc.
- [ ] Con AltGr, e con Ctrl+Maiusc+1 (che sulla tastiera italiana è «!»), non succede niente.
- [ ] Mentre si scrive in una casella, nella ricerca o nel menu «⋯» non cambiano pagina.
- [ ] **Con una richiesta di permesso aperta**: cambiano pagina, ma non consentono niente, e la selezione non finisce mai da sola su «Consenti».

**C. La tessera in prestito** (Panoramica su «Orologio»)
- [ ] Serve la quarta tessera calma (di serie è Casa) e un modulo senza tessera con qualcosa da guardare: per esempio un impegno dell'Agenda fra meno di 10 minuti. Aprendo il pannello, l'Agenda sta al quarto posto col segno «in prestito» e nella fascia si legge «Casa tornerà qui».
- [ ] A pannello aperto le tessere non cambiano mai da sole.
- [ ] Aprire la pagina dell'Agenda e tornare: la tessera è di nuovo di Casa. Chiudere e riaprire: l'Agenda non la riprende per lo stesso impegno, ma la riprende per uno nuovo arrivato a pannello chiuso.
- [ ] «in prestito» › «Rimetti Casa»: la tessera torna subito. Un doppio clic non apre anche la pagina di Casa.
- [ ] «in prestito» › «Tieni qui»: il segno sparisce, l'Agenda resta lì anche riaprendo, e in Impostazioni sta subito prima di Casa.
- [ ] Una richiesta di permesso arrivata col menu «in prestito» aperto: Ctrl+Invio non consente finché il menu è aperto.
- [ ] Se c'è uno schermo a tocco: dopo una scelta dal menu il primo tocco vale, tranne dove stava il menu.

**D. Frecce e giro di benvenuto**
- [ ] Nella Griglia ↑ e ↓ passano fra le due righe di carte.
- [ ] Una richiesta di permesso vera durante il giro (menu «⋯» › «Giro di benvenuto»): il contenuto non scorre e chiusa la richiesta si torna al giro.
- [ ] Il passo «Moduli» è uguale a prima.

**E. La ricerca**
- [ ] Premere Tab, poi clic su «Cerca» e scrivere: le lettere finiscono nel campo. Lo stesso dopo un clic sul muto a ricerca aperta.
- [ ] A ricerca aperta, un clic in barra su «Panoramica» o «Tutte le app» la chiude.
- [ ] Una richiesta di permesso vera a ricerca aperta la chiude, e la selezione non va da sola su «Consenti».
- [ ] Con Narrator, nell'Orologio e a ricerca aperta: «Tutte le app» chiude il velo.

**F. Le impostazioni di prima**
- [ ] Al primo avvio dopo F6 non si è perso niente: moduli spenti, collegamenti, Casa, Google e Claude come prima.

### Da sapere
- **Pagine di carte e «Tutte le app» nella barra oggi non si vedono**: i moduli sono 8 e quelli con una pagina 6. Le provano i test con moduli finti; dal vivo si vedranno con i prossimi due moduli. Allora andranno guardati anche lo scivolo col touchpad, che continua per inerzia, e due difetti d'aspetto durante lo scivolo: l'anello della selezione tagliato in alto e gli angoli delle carte sotto una richiesta.
- **Il PC può prendere in prestito la tessera** solo con la batteria sotto il 10 %. **Mail e Musica oggi mai**: i loro avvisi non sono abbastanza urgenti.
- Il pulsante d'azione della tessera ospite (per l'Agenda «Apri») non conta come «l'ho guardato»: conta aprire la pagina o toccare la tessera.
- Se si accende o si spegne un modulo, la selezione nel pannello resta sul posto e non segue il modulo. Se invece lo si sposta, lo segue.
- A ricerca aperta e con la selezione su una scheda della barra, spegnere o spostare un modulo dalle Impostazioni può togliere la tastiera al campo: basta un clic nel campo. È raro e non tocca i permessi.
- Se nel file lo stesso modulo è scritto due volte, vale la prima voce e l'altra si perde al primo salvataggio, come prima di F6.
- Le modifiche fatte a mano al file mentre isola è aperta si perdono al salvataggio dopo, come prima di F6.
- **Memoria e processore**: F6 non costa niente, né a riposo (circa 9 MB prima e dopo, processore sotto lo 0,03 %) né a pannello aperto (circa 16 MB e 0,07 % prima, 0,04–0,07 % dopo). Col PC molto carico e il pannello aperto isola ha scatti fino al 5 %, ma li aveva già prima di F6: se nell'uso danno fastidio si cerca da dove vengono.

### Da decidere
1. **La Griglia col settimo modulo con pagina**: non ha una scheda nella barra né «Tutte le app» (che c'è solo con l'Orologio); ci si arriva dalla sua carta, dalla ricerca e dalla pillola. Va bene, o la mettiamo anche lì?
2. **Un ordine solo anche per la pillola**: chi sta più in alto passa davanti a parità di urgenza. Va bene, o serve un ordine a parte?
3. **Non costruiti** perché non richiesti qui: trascinare le righe, scegliere quali moduli stanno in Panoramica o nella pillola, un «Gestisci i moduli» dentro la griglia. Ne serve qualcuno?
4. **Con 7 o 8 moduli** la frase nella fascia dell'Orologio («Niente ti aspetta») può sparire per fare posto ai moduli. Va bene?
5. **Il PC ospite con la batteria quasi scarica**: si tiene?

### Decisioni prese a nome di Paolo (da confermare)
- **D1–D16 del piano** (tra parentesi il costo se è sbagliata):
  - D1: Tab resta nella pagina di carte mostrata, le frecce passano a quella dopo (costo: una regola).
  - D2: la Panoramica si apre a pagina 1; con Backspace si ritrova la pagina lasciata (costo: una riga).
  - D3: il trascinamento volta pagina al rilascio, da 60 px in su; uno scatto di rotellina è una pagina (costo: si aggiunge lo spostamento dal vivo).
  - D4: nei 280 ms del cambio pagina clic, Invio e «tieni premuto» non valgono (costo: un clic velocissimo va ripetuto).
  - D5: «Tutte le app» nella barra solo con l'Orologio e oltre 6 moduli con pagina (costo: vedi «Da decidere», 1).
  - D6: Ctrl+1…6 segue la barra, quindi l'ordine scelto (costo: una condizione).
  - D7: l'ordine sta nel gruppo «MODULI»; Agenti, Casa, PC e Collegamenti restano sempre accesi, perché spegnere Agenti spegnerebbe i permessi (costo: si sposta un gruppo).
  - D8: le parti non costruite (costo: qualche ora ciascuna; vedi «Da decidere», 3).
  - D9: un ordine solo per tutto, applicato subito (costo: un secondo ordine per la pillola).
  - D10: cede il posto solo chi è calmo o vuoto; prende il posto il più urgente (costo: una condizione).
  - D11: «in prestito» sta al posto della parola dello stato, nel suo colore, ed è anche il pulsante del menu; niente clic destro (costo: si aggiunge un gesto).
  - D12: aperta la pagina dell'ospite il prestito finisce, e non torna finché non c'è qualcosa di nuovo (costo: un avviso già visto resta nella fascia).
  - D13: «Tieni qui» mette l'ospite subito prima di chi ha ceduto, nell'ordine salvato (costo: cambia anche la barra).
  - D14: chi ha ceduto sta sempre per primo nella fascia (costo: un posto in meno per gli altri).
  - D15: le voci di `moduli` senza id si conservano, in fondo (costo: nullo).
  - D16: nel giro, oltre 4 interruttori le righe si abbassano; dal sesto l'elenco scorre (costo: nullo oggi).
- **Decise durante il lavoro**:
  - Tornando a pagina 1 dalla scheda, da «Tutte le app» o all'apertura la pagina cambia di colpo, senza scivolare (costo: una chiamata).
  - Un modulo già guardato torna «nuovo» anche se si calma a pannello chiuso (costo: nessuno trovato).
  - Il testo sotto «MODULI» dice che contano solo i moduli accesi; nel piano non c'era (costo: nessuno).
  - Con più di 8 moduli, spegnerne uno nell'istante in cui si preme una carta può aprire quella accanto (costo: un clic).
  - Il secondo clic di un doppio clic è ignorato dove stava il menu del prestito, finché il puntatore non si sposta di 4 px (costo: una soglia).

---

## I1 — Agente disco (motore) (codice fino a `f371f8e`)

In breve: un processo a parte che legge le cartelle indicate e riferisce due cose, i file identici e i file che sembrano versioni dello stesso. Non cambia, non sposta e non elimina niente. In isola non si vede ancora: pagina, avvisi e scelta delle cartelle arrivano con I2.

### Da provare

**Come si lancia.** Non c'è ancora un pulsante: il giro parte da un comando, meglio insieme a Claude. In PowerShell, dalla cartella del progetto:
`powershell -ExecutionPolicy Bypass -File .superpowers\sdd\2026-12-29-assistente-i1-agente-disco-motore\misure-i1\giro.ps1 -Cartella "$env:USERPROFILE\Downloads"`
Mostra a schermo i primi 5 gruppi di doppioni e i primi 5 di versioni (di più con `-Gruppi 10`) e i conteggi. Non serve chiudere isola. L'elenco delle impronte sta in una cartella temporanea, che lo script cancella alla fine, anche fermandolo con Ctrl+C.

**Quale codice gira.** Lo script lancia una copia di `assistente.exe` costruita da `2ebfb12`, più vecchia del codice descritto qui. Alla lettura i gruppi trovati sono gli stessi; cambiano la memoria (nel caso peggiore 149 MB invece di 142), la pausa e l'arresto, che lì durante l'ultimo controllo dei doppioni non ascoltano, e le cartelle vietate: quella copia ne ha ancora una in più, scritta nel codice, che ora si esclude solo se richiesto. Per provare il codice di adesso va prima ricostruita la copia. Lo script e la copia stanno solo sul PC di sviluppo, non nel repository.

- [ ] **Un giro su Download, in sola lettura.** Controllare a mano 5 gruppi di doppioni: sono davvero lo stesso file, e dimensione e percorsi sono giusti. Guardare anche i gruppi di versioni: quanti sono versioni vere e quanti no?
- [ ] Dopo il giro i file di Download sono quelli di prima: stesso numero, stesse date.
- [ ] Mentre il giro lavora il PC si usa come sempre.
- [ ] **OneDrive, i file solo online.** Prendere una cartella di OneDrive con file che hanno la nuvoletta, lanciare il giro su quella e guardarla di nuovo: le nuvolette ci sono ancora e niente si è scaricato. Nei conteggi quei file stanno in `solo_cloud`, e lo script spiega ogni conteggio.
- [ ] **OneDrive, i file già sul PC** (spunta verde): si leggono, e quindi non finiscono tutti in `negati` o `solo_cloud`. Con cartelle OneDrive vere non è mai stato provato.

### Da sapere
- **«Identici» vuol dire stessa impronta di tutto il contenuto**, calcolata in questo giro o in uno passato se da allora il file non risulta cambiato. Un programma può nascondere apposta una modifica: VeraCrypt lo fa coi suoi contenitori. Per questo I2, prima di proporre un'eliminazione come sicura, rileggerà sempre tutte le copie.
- **Cosa non si legge mai**: le cartelle escluse da chi lancia il giro (nello script, `-Escluse "C:\una;C:\altra"`), quelle di Windows, dei programmi e `AppData`, i progetti Git, collegamenti e giunzioni, unità di rete e chiavette, i file solo online, quelli modificati nelle ultime 24 ore e quelli che un altro programma ha aperti in scrittura. Per le 24 ore, il più recente di un gruppo di versioni può non essere l'ultima.
- **Una cartella rifiutata ferma tutto il giro**, e per ora il motore non dice quale. Succede con una cartella dentro un progetto Git, e con una cartella esclusa che non esiste più.
- Se fra due cartelle scelte, una dentro l'altra, c'è un progetto Git o una cartella illeggibile, quella interna non si legge.
- **«Arrivato in fondo» non vuol dire «visto tutto»**: «nessun doppione» vale solo se `negati` e `cambiati` sono a zero, e solo per i file che si guardano. Restano fuori apposta quelli recenti, solo online, coi nomi illeggibili o sotto la soglia, i progetti Git e le cartelle vietate.
- Fermando il giro mentre confronta i file, se il lavoro non si ferma entro un secondo e mezzo non compare nessuno dei doppioni del giro, nemmeno quelli già trovati. Succede con un disco lento o bloccato; nella copia che lo script lancia, anche durante l'ultimo controllo di un gruppo enorme. Il giro dopo li ritrova in fretta.
- Leggere un file può aggiornarne la data di ultimo accesso, dove Windows la tiene. La data di modifica non cambia.
- In pausa nessun file resta aperto, ma può restarlo una cartella: finché non si riprende, Windows può rifiutare di rinominarla o toglierla.
- L'elenco delle impronte tiene al più 450.000 file e conserva anche i nomi di quelli spariti. Quando è pieno i file nuovi si rileggono a ogni giro. La pulizia si decide in I2.
- Casi rari accettati, sempre in sola lettura: un collegamento fisico che sta in una cartella scelta si legge, anche se il file sta pure in una cartella esclusa; così un disco fisso montato dentro una cartella scelta, l'`AppData` di un altro utente spostata con una giunzione e scelta apposta, e una cartella dentro un archivio Git «bare».
- **Le versioni si riconoscono solo dal nome.** Non si vedono i segni attaccati («EsempioV2») né quelli davanti («Copia di documento»). «Figura (1)», «Figura (2)» e così via non sono versioni, ma se c'è anche «Figura» escono tutte.
- **Memoria e tempi**: al più 141,9 MB nel caso peggiore provato (200.000 file tutti da confrontare e l'elenco delle impronte già pieno; il tetto è 150), e in poco più di 5 minuti. Isola a riposo non cambia: circa 9 MB prima e dopo. Gli altri numeri sono nel CHANGELOG, «I1, chiusura: misure».

### Da decidere
1. **La soglia dei doppioni a 100 KB**: sotto, i file identici non si segnalano. Va bene, o la alziamo (meno gruppi, solo quelli che contano) o la abbassiamo?
2. **I segni di versione**: oggi `(1)` fino a tre cifre, `v2`, `v2.1`, `rev3`, una data in fondo e le parole «copia», «copy», «def», «definitivo», «finale», «ok», «bozza». Ne manca qualcuno, o qualcuno è di troppo?
3. **Le date nel nome.** Nel motore di I1 due documenti periodici, «elenco 2026-11-01» e «elenco 2026-12-01», risultano versioni dello stesso file. Così anche le scansioni e le foto con la sola data (`Scan_20261201`, `IMG_20261201`), e le serie numerate con una data nel nome («Figura 2026-06-01 (1)», «Figura 2026-06-01 (2)»). Sono documenti diversi: conviene non contare più la data come segno, contarla solo insieme a un altro segno, o lasciare così? Con I2 la data da sola non conta più: vedi «Da decidere», 2, nella sezione I2.

---

## I2 — Agente disco (pagina) (codice fino a `a7fa728`)

In breve: il nono modulo, Disco. Guarda le cartelle che scegli tu, propone che cosa togliere o spostare, e agisce solo dopo un tuo sì nella pagina. «Eliminare» vuol dire sempre Cestino. È spento finché non lo accendi in Impostazioni › Isola › Moduli.

### Da provare

**A. Prima una cartella di prova**, con copie di file che puoi perdere: qualche doppione oltre i 100 KB, un paio di «documento v1» e «documento v2». I file devono avere più di 24 ore, se no si saltano.
- [ ] Accendere Disco, poi Impostazioni › Disco: la prima accensione propone le cartelle di Windows. Spegnerle, aggiungere solo quella di prova, premere «Comincia». Prima di «Comincia» non parte niente.
- [ ] Il pulsante che aggiunge una cartella apre la finestra di scelta di Windows, davanti alle Impostazioni; annullandola non cambia niente. Finora la finestra vera non è mai stata aperta.
- [ ] Scegliere apposta una cartella che non va (un disco intero, una cartella di Windows, una di rete): dice perché.
- [ ] «Controlla ora»: le proposte sono giuste? I file e i pesi sono quelli veri?
- [ ] **Un doppione nel Cestino**: servono due sì, e il secondo ripete quanti file e quanto pesano. Guardare nel Cestino che ci sia, poi «Rimetti a posto».
- [ ] Un doppio clic sul sì, e Invio tenuto premuto: vale una volta sola.
- [ ] «Vedi i file» e «Apri la cartella» aprono Esplora file sulla cartella giusta, mai il file.
- [ ] Cambiare un file dopo che è comparsa la proposta, poi dire sì: non lo tocca e lo dice.

**B. Poi Download vero.** Spostamenti e installer si propongono solo per i file della cartella Download di Windows: con la cartella di prova non si vedono.
- [ ] **Uno spostamento**: mettere prima in Download un file di prova vecchio più di 24 ore, e scegliere nelle Impostazioni una destinazione sullo stesso disco per la sua categoria. Un sì, poi «Fatto» › «Rimetti a posto»: il file torna dov'era, identico. La cartella creata per l'arrivo resta, vuota.
- [ ] Le proposte per genere: gli installer sono di programmi che hai davvero? Le categorie sono giuste?
- [ ] Un file scaricato oggi non compare.
- [ ] «No» e «Più tardi» su una proposta: al controllo dopo non torna.
- [ ] Usare il PC mentre controlla: si sospende da solo appena muovi il mouse, se era partito da solo.

**B2. La finestra di Windows sul Cestino** (mai vista finora: da fare insieme, **su un file inventato**)
Compare solo se i due controlli di isola sul Cestino sbagliano, quindi con isola di solito non si riesce a farla uscire. Si guarda con un programma di prova preparato apposta, mai su un file vero.
- [ ] Che cosa dice la finestra, e se si capisce che «Sì» elimina per sempre. Compare davanti alle altre o resta dietro?
- [ ] «No» lascia il file dov'è, identico, e **non compare una seconda finestra**, nemmeno con più file scelti: gli altri restano dove sono, e la pagina lo dice. Lo stesso chiudendola con la X.
- [ ] Senza rispondere per due minuti la finestra sparisce da sola, il file è ancora lì e la pagina dice «Windows si è fermato a chiedere, o non ha risposto: il file è rimasto dov'è.»
- [ ] Con la finestra aperta, salvare il file da un altro programma: la finestra sparisce entro pochi secondi, la versione nuova è intatta e la pagina dice «Il file di prima non c'è più: al suo posto ce n'è un altro, che non ho toccato.»

**C. OneDrive vero** (mai provato con cartelle vere)
- [ ] Una cartella di OneDrive fra quelle guardate: le copie lì si vedono come «nel cloud» e non si possono scegliere per il Cestino.
- [ ] I file con la nuvoletta restano con la nuvoletta: niente si scarica.
- [ ] Se usi una libreria di SharePoint sincronizzata, lo stesso. Google Drive e Dropbox vanno segnati a mano fra le cartelle nel cloud.

**D. Quando qualcosa va storto** (sempre con la cartella di prova)
- [ ] Chiudere isola durante uno spostamento o un Cestino di molti file: finisce il file che ha in mano e si ferma. Alla riapertura «Fatto» dice il vero file per file.
- [ ] Spegnimento del PC durante un'azione: alla riaccensione, se c'è qualcosa da controllare, un avviso porta lì. Al più resta un file «non si sa».
- [ ] A isola chiusa, rovinare `disco.json` (farne prima una copia): Disco si ferma e lo dice, non riparte di serie. Le Impostazioni mandano alla pagina Disco, che ha due pulsanti. **Qui si scrive subito, senza «Comincia»**: «Rimetti quelle di prima» le rimette al clic; «Ricomincia…» chiede un secondo sì, poi riparte dalle cartelle di Windows, Download compreso (nelle Impostazioni rimettere quella di prova). In tutti e due i casi accanto al file resta la copia di quello rovinato (`disco.json.rotto-1`), e Disco torna a lavorare. Provare prima «Ricomincia…» e poi «Annulla»: non cambia niente.
- [ ] **Facoltativo, solo prima del punto A**, quando «Comincia» non è mai stato premuto. A isola chiusa mettere un `disco.json` con dentro una parola qualsiasi in `%LOCALAPPDATA%\itsyhome\assistente\data`, poi accendere Disco e aprire Impostazioni › Disco: c'è «Ricomincia da capo», poi le cartelle con «‹ Indietro». Qui invece niente cambia fino a «Comincia». «Riprendi quelle di prima» compare solo se c'è già una configurazione confermata: a questo punto non c'è, e la coprono solo le prove automatiche, come il salvataggio riuscito a metà e il file cambiato mentre si sceglie.
- [ ] A isola chiusa, togliere a mano una cartella esclusa dal file: la pagina dice che cosa è cambiato, e «Confermo» si accende solo dopo aver visto tutto l'elenco.
- [ ] Rinominare una cartella esclusa: Disco si ferma e dice quale manca. «Indica dov'è ora» la ritrova.

**E. Tastiera, Narrator, tocco, aspetto**
- [ ] Con la sola tastiera: scegliere una proposta, dire no, dire sì, annullare la seconda conferma con Esc.
- [ ] Narrator: ogni pulsante dice di quale proposta parla. Due conferme di fila non fanno due azioni: la prima porta sul pulsante, la seconda risponde.
- [ ] **Schermo a tocco, se c'è**: i sì chiedono che il puntatore si sia mosso, per non prendere un clic destinato ad altro. Al tocco i sì rispondono, o restano muti?
- [ ] Impostazioni › Disco con la finestra a dimensione normale: nelle categorie i tipi di file si leggono solo in parte e un nome lungo si taglia. È il prezzo del menu accanto al nome: va bene?
- [ ] Con 9 moduli accesi la Griglia ha due pagine di carte: guardare lo scivolo col touchpad e i due difetti d'aspetto descritti in F6.

### Da sapere
- **Ubuntu, macOS, Cestino vero e catena intera si vedono solo dopo il push**, su GitHub Actions. Sul PC di sviluppo queste prove si saltano. **Disco non si rilascia finché non sono verdi.**
- **Contro l'eliminazione per sempre le difese sono tre**: il controllo del Cestino prima, lo stesso controllo un istante prima della mossa, e l'avviso di Windows. Il vecchio secondo controllo da solo non bastava: su GitHub, con un Cestino troppo piccolo per il file, Windows lo eliminava lo stesso.
- **Che cosa fa oggi**: installer di programmi già installati e doppioni nel Cestino, scaricati spostati per categoria, versioni solo mostrate. I file grandi e fermi, gli altri dischi, la rete e Claude arrivano dopo.
- **Le proposte non si salvano**: riaperta isola la carta dice «Ancora da controllare» fino al controllo dopo.
- **Dei doppioni si confronta il contenuto**, non i permessi, la cifratura di Windows o le date: la copia che resta può averli diversi.
- **I doppioni dentro una destinazione si propongono**, se la destinazione sta in una cartella guardata. Esempio: `Documenti` è guardata e `Documenti\Archivio` è una destinazione; se lo stesso file è in tutte e due, Disco può proporre di togliere la copia archiviata, perché di serie tiene quella col percorso più corto. Si vede quale resta e si può cambiare, servono due sì, si passa dal Cestino e una copia resta sempre. Il progetto diceva di non proporli (vedi «Da decidere», 13).
- **Un gruppo di versioni può non avere l'ultima**, se è delle ultime 24 ore: la pagina scrive «Escluse le ultime 24 ore».
- **In pausa** il controllo non tiene aperta nessuna cartella: le puoi rinominare, spostare o togliere. Quando riprende rilegge da capo quella che aveva lasciato a metà.
- **Fermando un controllo a metà** il suo risultato, anche incompleto, prende il posto di quello di prima: se si era fermato prima di aver confrontato i file, **spariscono anche le proposte di doppioni che vedevi già**, fino al controllo dopo, che riprende da ciò che era già letto. Nessun file si tocca, e la pagina dice che il controllo non è arrivato in fondo. Si corregge in I3, perché cambia il modo in cui il motore parla con isola.
- La pagina dice quanti file ha guardato, non quanti minuti mancano.
- Il motore legge solo i programmi `.exe`, non i pacchetti `.msi`: un installer `.msi` non viene mai proposto come già installato.
- Le parole che indicano una versione e le 24 ore non hanno ancora un'impostazione.
- **Memoria: tre limiti superati**, e non corretti (vedi «Da decidere», 12). Isola a riposo passa da 9,0 MB a 9,1 col modulo spento e a 9,5 col modulo acceso, contro 0,2 MB in più concessi. Col pannello aperto da 16,1 a 16,4 e a 16,9. Il processore resta come prima. Dopo un controllo si aggiunge il suo risultato: circa 1 MB di solito, quasi 26 nel caso più grande possibile.
- **Il motore** usa 143 MB con 200.000 file da confrontare, ma 248 con 450.000: il tetto era 150. Succede solo se così tanti file hanno la stessa dimensione di un altro e superano la soglia.
- **Ricontrollare un file finito nel Cestino** costa quanto leggerlo: circa un quarto di secondo ogni 100 MB, misurato con un Cestino finto e file già in memoria.
- **Non misurata**: isola aperta proprio sulla pagina Disco.

### Da decidere
1. **Destinazioni solo sullo stesso disco del file** (D3): per spostare su un altro disco si aspetta I3. Va bene?
2. **Le date nel nome** (D6): una data da sola non fa una versione, quindi «elenco 2026-11-01» ed «elenco 2026-12-01» sono documenti diversi. Resta un caso: con anche un altro segno, «verbale def 2026-11-01» e «verbale def 2026-12-01» risultano versioni. Va bene? (Risponde anche alla domanda 3 di I1.)
3. **Quando proporre un installer** (D9): solo se fra i programmi installati ce n'è uno con lo stesso nome e la stessa versione, o una più nuova. Sbaglia in due casi: se il programma è stato tolto ma la sua voce è rimasta nell'elenco, e se il file è un programma portatile con lo stesso nome. In tutti e due finisce nel Cestino, dopo due sì. Va bene?
4. **La soglia dei doppioni a 100 KB**, che ora si cambia nelle Impostazioni: quella di serie va bene?
5. **I segni di versione**: `(1)`, `v2`, `rev3`, «copia», «copy», «def», «definitivo», «finale», «ok», «bozza». Ne manca qualcuno, o qualcuno è di troppo?
6. **Una copia in OneDrive e una in Download**: non si propone mai di togliere quella in Download, perché fuori dal cloud è l'unica. È prudente, ma è un caso comune. Lo lasciamo?
7. **Il «No» scade dopo 12 mesi**: poi la proposta può tornare. Va bene, o deve valere per sempre?
8. **Un controllo completo al giorno**, invece di uno leggero ogni giorno e uno profondo a settimana come era scritto all'inizio. Dal secondo in poi rilegge solo i file cambiati: con 450.000 file finti da un byte, 10 minuti il primo e 4 il secondo. Con file veri il primo dura di più, non sappiamo quanto. Va bene?
9. **Il riepilogo torna a ogni controllo** anche se le proposte sono le stesse di ieri. Lo vuoi solo quando c'è qualcosa di nuovo?
10. **La prima accensione sta nelle Impostazioni**, non nel pannello come nella bozza che avevi approvato. Va bene?
11. **Un caso raro legato alla 10**: se c'è già un file di impostazioni mai confermato, la prima accensione mostra le sue cartelle senza dire che vengono da lì; destinazioni e cloud si vedono solo in «Altre impostazioni». Lo facciamo dire?
12. **La memoria oltre i limiti** (numeri in «Da sapere»): accettiamo quasi mezzo MB in più a modulo acceso, o lo si riduce prima del rilascio? Lo stesso per il risultato tenuto in memoria e per il motore con centinaia di migliaia di file da confrontare.
13. **I doppioni dentro una destinazione** (vedi «Da sapere»): li vogliamo proporre o no? Va deciso prima di I3, quando le copie in una destinazione conteranno come archivio.

### Decisioni prese a nome di Paolo (da confermare)
Tra parentesi il costo se è sbagliata.
- **Un solo tipo di controllo**, completo, una volta al giorno (costo: un campo nel protocollo; vedi «Da decidere», 8).
- **Un aggiornamento di isola aspetta Disco al più 3 minuti**, poi si riapre la versione di prima: isola non deve restare chiusa (costo: un numero).
- **Com'è andata un'azione lo scrive anche il processo che la fa**, in un file suo, compreso il posto dov'è finito il file: così non si perde se isola si chiude (costo: un file piccolo in più).
- **Finito il controllo, il motore ha 3 minuti per riordinare il suo elenco**; se è isola a lasciarlo, 30 secondi. Poi si chiude (costo: un numero).
- **Le proposte non si salvano sul disco**, per non lasciare in giro altri file con i tuoi nomi (costo: dopo un riavvio serve «Controlla ora»).
- **Un file da controllare si avvisa una volta sola**, e di nuovo se si viene a sapere altro (costo: un avviso di troppo).
- **«Confermo» si accende solo dopo aver visto tutto l'elenco** di ciò che è cambiato da fuori (costo: uno scorrimento in più).
- **I pulsanti in alto nella pagina rispondono subito**, senza il controllo «hai visto proprio questo?» dei sì: nessuno di loro sposta o elimina (costo: si può fermare un ordine che si voleva tenere, e va ridato).
- **La prima accensione nelle Impostazioni** (costo: una vista in più nel pannello).
- **Niente comincia senza «Comincia»**, nemmeno dopo aver ripreso le impostazioni di prima (costo: una schermata in più in un caso raro).
- **Se Windows non risponde, due minuti e poi isola lascia perdere** quel file e si ferma (costo: un numero; chi risponde «Sì» più tardi non elimina niente).
- **Il Cestino pieno o spento fa rifiutare**, perché Windows eliminerebbe per sempre (costo: qualche rifiuto di troppo).
- Due scelte solo interne, che non si vedono: la prova sui tempi confronta due misure invece di un limite fisso, e le impostazioni di Disco stanno in un file di codice a parte.
