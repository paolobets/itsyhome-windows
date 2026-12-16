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
