# isola — Agente disco (design)

Stato: **approvato il 29/12/2026**; revisione del 30/12/2026 **approvata lo stesso giorno**: l'agente è generico
e ciò che dipende dalla persona sta nella configurazione (§5 bis).
Regole comuni: valgono quelle di `2026-12-16-assistente-punti-restanti-design.md` §1 (qui «PR §1»). Ciò che è marcato
**«da verificare al piano»** va letto sulla documentazione ufficiale prima di scrivere codice.

Legenda: **[P]** deciso dal proprietario del progetto · **[C]** scelta tecnica detta e non contestata · **[N]** scelta
tecnica nata scrivendo questo documento, da confermare.

## 1. Intento
Il disco del PC si riempie e i file si accumulano senza ordine. L'agente controlla a intervalli, capisce cosa sono i file,
propone cosa farne, chiede, impara dalle risposte. Quali cartelle guardare, dove mettere i file e quante copie tenere lo
decide chi usa isola.

## 2. Obiettivi, non obiettivi, anti-obiettivi
**Obiettivi**
1. Controllo periodico di spazio, cartelle che crescono, file scaricati, destinazioni e loro copie.
2. Proposte con numeri, a cui rispondere **Sì / No / Più tardi** da isola.
3. File scaricati riconosciuti: spostare, archiviare, eliminare perché già gestiti, o lasciare.
4. Doppioni, versioni diverse dello stesso file, raccolte sovrapposte.
5. Spostamento e archiviazione verso **destinazioni configurabili**, con verifica del contenuto; controllo nel tempo che i
   file archiviati siano integri.
6. Regole imparate dalle risposte, leggibili e revocabili.
7. **Funziona su qualunque PC**: senza un NAS, senza dischi esterni, senza servizi di altri. Ciò che manca toglie una
   funzione, non il modulo.

**Non obiettivi**: programma di backup (l'agente può guardare l'esito di uno esistente); fusione automatica di versioni;
pulizia di Windows che richiede l'amministratore; Linux e macOS.

**Anti-obiettivi**: perdere un file; cancellare senza chiedere; mandare fuori dal PC il contenuto di un file da una
cartella non autorizzata; notifiche continue; rallentare il PC mentre lo si usa; valori personali scritti nel codice.

## 3. Decisioni
| # | Decisione | |
|---|---|---|
| A1 | L'agente si vede e si usa da isola | [P] |
| A2 | La memoria esterna delle regole è un **collegamento facoltativo** (§8): senza, tutto funziona con le regole sul PC | [N], da A18 |
| A3 | File che le regole non riconoscono: a Claude vanno **solo nome, tipo, data e cartella** (più la dimensione [N]); il contenuto **solo dalle cartelle autorizzate**, una volta per cartella; lì comprende anche foto e video | [P] |
| A4 | Impara dalle scelte | [P] |
| A5 | Le destinazioni sono organizzate per tipo di file. Categorie, cartelle e sottocartelle **si configurano**; c'è uno schema di partenza modificabile | per tipo [P]; configurabili, da A18 |
| A6 | Una versione diversa non è un doppione: si propone di archiviarla, mai di eliminarla | [C] |
| A7 | Le eliminazioni passano dal Cestino e chiedono **sempre**, in ogni modalità e anche con una regola. Non è un'eliminazione mettere nel Cestino un originale già archiviato con le copie richieste verificate: è la fine dell'archiviazione | [P], precisazione [N] |
| A8 | Dopo **3 risposte uguali** propone una regola; vale solo col sì, ed esegue da sola solo in «Analizza e intervieni» (A16) | [C] |
| A9 | Sempre fuori dal perimetro: cartelle di sistema e dei programmi. Ogni altra cartella da escludere **si configura** | [C], da A18 |
| A10 | Motore in un processo separato, avviato da isola solo quando c'è lavoro | [C] |
| A11 | Fuori da isola vanno solo regole e decisioni, mai l'elenco dei file | [C] |
| A12 | Collegamento della memoria spento: valgono le regole sul PC | [C] |
| A13 | L'originale lascia il PC solo quando esiste il **numero di copie verificate** scelto in configurazione, su dispositivi diversi. Di serie **2** | due copie [P]; numero configurabile [P] 30/12 |
| A14 | File in una cartella sincronizzata nel cloud: l'agente li legge e propone, ma **non li sposta e non li elimina** nella prima versione (§6), in nessuna modalità | [P] |
| A15 | Sui file già in una destinazione di rete l'agente **segnala soltanto**: non elimina e non rinomina | [P] |
| A16 | Due modalità: **«Analizza e proponi»**, dove ogni azione si autorizza, e **«Analizza e intervieni»**, l'unica in cui l'agente esegue da solo (§10) | [P] |
| A17 | Si costruisce dopo F6 e prima di H5 | [P] |
| A18 | **Generico**: cartelle, esclusioni, destinazioni, copie, soglie, orari e collegamenti si configurano. Nel codice nessun percorso, unità, host, nome o servizio di una persona | [P] 30/12 |

## 4. Approcci considerati
1. **Motore separato con pagina provvisoria, poi isola.** Utile prima, ma la pagina si butta.
2. **Tutto nel processo di isola.** Un programma solo; però la memoria di una scansione può restare al processo sempre
   acceso, e un blocco su un file porta giù isola.
3. **Dentro isola, col motore come processo figlio.** **Scelto**: toglie i due difetti della 2.

## 5. Architettura
```
 cartelle da ──► motore (processo a sé) ◄─ righe JSON, stdin/stdout ─► isola (modulo «Disco») ──► persona
 leggere e       solo file                                           rete, segreti, interfaccia
 destinazioni    nessun token                                         ├─► api-messaggi (Claude, H5.1)   facoltativo
                                                                      └─► memoria esterna (MCP)         facoltativo
```

**Motore** — crate `disco` (libreria), solo Windows (stub altrove), più un crate `disco-protocollo`. È un processo separato
ma **non un eseguibile in più**: isola avvia sé stessa con `assistente.exe --motore-disco`, che non apre interfaccia, tubo
né icona [N]. Motivo: H4 (PR §5.4) accetta un elenco chiuso di tre eseguibili e una versione già distribuita rifiuterebbe
un quarto. Il motore si ferma prima di un aggiornamento e riprende dopo. Una riga JSON per messaggio, esce se lo stdin si
chiude, non riceve token. **Non parla mai con Claude né con la memoria esterna, e non legge la configurazione**: cosa
leggere, cosa saltare e dove scrivere l'indice glielo dice isola a ogni giro. Finito il lavoro termina.

**Isola** — modulo `disco`, contratto `Modulo`, spegnibile, **spento di serie** [N]. Legge e salva la configurazione, decide
quando avviare il motore (sveglia singola del ponte, nessun timer continuo), mostra le proposte, parla con la rete,
conserva le regole. Il motore esegue solo azioni che isola gli ordina una per una; isola le ordina solo dopo un sì oppure,
in «Analizza e intervieni», nei casi di §10.

**Quando lavora** (frequenze di serie, modificabili) [N]
| Giro | Frequenza | Cosa |
|---|---|---|
| Leggero | ogni giorno | spazio libero, file scaricati, file nuovi o cambiati, stato delle destinazioni |
| Profondo | ogni settimana | doppioni, versioni, raccolte sovrapposte, cartelle che crescono |
| Integrità | ogni settimana, una fetta | rilegge parte dei file archiviati: tutto entro circa 3 mesi |

I giri partono solo con PC inattivo, alimentatore collegato, nessun Focus né schermo intero e almeno 2 GB di RAM
disponibile. Priorità bassa di CPU e disco. Se si torna al PC, il giro si sospende e poi riprende da dov'era. Un giro
saltato si recupera appena possibile, senza accumularsi. «Controlla ora» ignora inattività e alimentatore, non la RAM.
Un'azione già approvata non aspetta l'inattività.

## 5 bis. Configurazione (A18)
Si cambia tutto da Impostazioni › Disco; sta in `disco.json` (§12), sul PC. Alla prima accensione una guida breve chiede
solo cosa guardare e se c'è una destinazione, poi si può cambiare idea [N].

| Voce | Di serie | Note |
|---|---|---|
| Cartelle da guardare | Download, Desktop, Documenti, Immagini, Video, **chieste a Windows** e mai scritte come percorsi | si tolgono e se ne aggiungono altre |
| Cartelle escluse | nessuna | si aggiungono a quelle di sistema, che non si possono togliere |
| Cartelle sincronizzate nel cloud | OneDrive, riconosciuto da solo | altri servizi si segnano a mano: valgono le stesse protezioni (A14) |
| **Destinazioni** | **nessuna** | elenco, vedi sotto |
| Categorie | Documenti, Foto, Video, Musica, Programmi, Altro | per ognuna: destinazione e sottocartella; se ne aggiungono, rinominano e tolgono |
| Copie verificate prima di togliere l'originale | 2 | da 1 a 3 |
| Soglie | doppioni da 100 KB; avviso sotto il 15 % di spazio libero; «fermo» dopo 6 mesi | [N] |
| Quando lavorare | tabella di §5 | |
| Modalità | «Analizza e proponi» | §10 |
| Claude | spento | §7: cartelle autorizzate, cartelle «mai a Claude», tetto giornaliero |
| Memoria esterna | nessuna | §8 |

**Una destinazione** ha un nome scelto dalla persona, un percorso, un ruolo e, se serve, il segno «copia di sicurezza di …».
| Dove sta | Come si comporta |
|---|---|
| Cartella sullo **stesso disco** del file | **Spostare**: solo una rinomina, il file resta sul PC e A13 non serve. Mette ordine, non libera spazio, e la proposta lo dice |
| **Altro disco** interno o esterno | **Archiviare** (§9): copia, verifica, poi A13 |
| **Condivisione di rete** (`\\server\cartella` o unità collegata) | **Archiviare** (§9). Le credenziali restano a Windows |
| Cartella **sincronizzata nel cloud** | si può **copiarci** un file; non conta come copia di A13, perché propaga le cancellazioni |

Regole delle destinazioni:
- **«Nel cloud» vince sempre** sulle altre righe: se la destinazione o il file è in una cartella sincronizzata, anche sullo
  stesso disco, si può solo copiare, con un sì ogni volta, anche in «Analizza e intervieni».
- «Stesso disco» vuol dire stesso **volume**. Un'altra partizione dello stesso disco fisico si tratta da altro disco, ma
  non aggiunge una copia: il dispositivo è uno solo.
- isola salva l'**identità del volume**, non solo la lettera o il percorso. Se dietro lo stesso percorso c'è un altro disco,
  la destinazione è mancante: non ci si scrive e le sue copie non contano.
- Prima di salvarla isola la prova: esiste, si può scrivere (un file di prova suo, poi tolto; mai nelle copie di
  sicurezza, che si leggono soltanto), quanto spazio ha, di che tipo è. Mai una cartella di sistema o dei programmi, mai dentro una cartella esclusa.
- Il percorso si confronta risolto, non come testo. Due destinazioni sullo stesso dispositivo fisico contano come **una**
  copia; se isola non riesce a capirlo, lo chiede e nel dubbio conta una.
- Una destinazione dentro una cartella da guardare non si rilegge come se fosse da riordinare, e una cartella da guardare
  dentro una destinazione si rifiuta: ciò che è archiviato non torna fra le cose da archiviare.
- Destinazione che manca (disco scollegato, server spento): non è un errore. Le proposte aspettano, un solo avviso se
  manca da più giorni di quanti scelti (di serie 3).
- Toglierla o cambiarla non sposta né cancella niente di ciò che c'è già dentro.
- **Con 1 sola copia** richiesta la scelta spiega il rischio, e l'originale non si toglie mai da solo: serve un sì ogni
  volta, anche in «Analizza e intervieni» [P] 30/12.
- **Senza destinazioni** l'agente cerca, riferisce e propone solo ciò che non ne ha bisogno: installer, doppioni, pulizia.

Un'esclusa che non esiste più ferma il giro invece di essere saltata: isola lo dice e chiede cosa fare. Lo stesso se una
cartella di Windows spostata altrove non si può controllare. Una cartella da guardare che cade dentro un'esclusa si toglie
dal giro, e la pagina lo mostra.

**Configurazione persa o cambiata da fuori.** Se `disco.json` manca dopo la prima accensione, non si legge o è di una
versione che non si conosce, **il modulo si ferma** e chiede: mai ripartire coi valori di serie, che farebbero sparire
escluse, copie scelte e segni «nel cloud». Ogni protezione ridotta fuori da isola (esclusa tolta, meno copie, segno «nel
cloud» tolto, destinazione nuova o cambiata, modalità «intervieni») resta sospesa finché non si conferma.

## 6. Cosa guarda e come capisce
**Perimetro**: le cartelle configurate (§5 bis) e le destinazioni. **Mai**: Windows, Program Files, ProgramData, AppData,
le cartelle escluse, collegamenti e giunzioni (non si seguono), file solo-cloud non scaricati (leggerli li scaricherebbe),
file aperti o modificati nelle ultime 24 ore. Le cartelle che contengono un repository git si saltano intere.

**Cartelle nel cloud.** Eliminare lì un file lo toglie anche dal cloud e dagli altri dispositivi. Perciò (A14):
- il motore marca i file e la proposta lo dice. Se non si riesce a sapere se una cartella è sincronizzata, vale come se lo fosse;
- per liberare spazio propone, dove il servizio lo permette, «Tieni solo nel cloud» (da verificare al piano), dopo aver
  controllato che il file sia sincronizzato;
- può **copiare** un file in una destinazione, lasciando l'originale;
- non conta come una delle copie di A13.

**Ordine del riconoscimento**: 1) regole attive; 2) regole fisse; 3) Claude con i soli metadati, se acceso; 4) domanda.

| Controllo | Regole fisse | Proposta |
|---|---|---|
| Installer | tipo, firma, versione, programma già installato alla stessa versione o più nuova | eliminare |
| Scaricati | tipo, età, sito di provenienza (`Zone.Identifier`) | spostare, archiviare, eliminare, lasciare |
| Doppioni | stessa dimensione → impronta parziale → **SHA-256 completo** | tenere una copia, scegliendo quale |
| Versioni | nome uguale tolti `(1)`, `v2`, `copia`, `def`, date; stesso tipo; contenuto diverso | tenere l'ultima, archiviare le altre |
| Raccolte | due cartelle con molti file identici | mostrare cosa c'è solo da una parte e cosa in entrambe; **nessuna unione automatica** |
| Grandi e fermi | dimensione e data di modifica | archiviare |

- Solo l'SHA-256 completo permette di chiamare due file «identici». Collegamenti fisici allo stesso file non sono doppioni.
- I doppioni fra il PC e una destinazione sono normali durante l'archiviazione e non generano proposte; **una copia che
  conta per A13, in qualunque destinazione, non si propone mai** come doppione da eliminare.
- Doppioni e versioni **dentro una destinazione di rete** compaiono come segnalazione, senza Sì (A15): una condivisione di
  norma non ha il Cestino di Windows, quindi un'eliminazione non sarebbe reversibile.
- La data non basta a dire qual è l'ultima versione: la proposta mostra date e dimensioni, e la scelta si può cambiare.

## 7. Claude (A3), facoltativo
**Passo A.** Un gruppo di file ignoti (al più 50 al giorno [N], modificabile) va a `api-messaggi` con nome, estensione,
dimensione, data e cartella relativa al perimetro. Mai il percorso assoluto, mai il sito di provenienza, mai il contenuto.
All'accensione una riga lo dice chiaramente: anche un nome di file può contenere dati personali. Un elenco di cartelle
«mai a Claude» vale per A e per B.

**Passo B, il contenuto.** Se A non basta e il file sta in una **cartella autorizzata**, isola ne manda il contenuto senza
chiedere di nuovo. Fuori da quelle cartelle il contenuto non parte mai: il file resta una domanda.
- L'autorizzazione si dà in Impostazioni › Disco, cartella per cartella. Vale per le sottocartelle, è spenta di serie e si
  toglie quando si vuole. Prima di attivarla una riga dice: «Il contenuto dei file di *cartella* potrà andare ad Anthropic».
- L'elenco «mai a Claude» vince sempre, anche dentro una cartella autorizzata.
- **Documenti**: testo estratto sul PC (`.txt`, `.md`, `.csv`, `.docx`, PDF); le scansioni vanno come immagini.
- **Foto**: una copia ridotta, senza metadati (posizione, apparecchio) [N].
- **Video**: solo pochi fotogrammi ridotti, mai il filmato né l'audio [N]. Come estrarli: da verificare al piano.
- Conta nel tetto giornaliero e ogni invio finisce nel registro (§12): file, quando, quanto.

**Risposta**: uscita strutturata con elenchi chiusi: categoria, sicurezza (alta/bassa), motivo breve. Tutto il resto si
scarta. Si mandano solo i nomi delle categorie di serie: quelle aggiunte e **le cartelle delle destinazioni non si
mandano**, perché possono contenere nomi di persone; la destinazione la ricava isola in locale. Nomi e contenuti sono
**testo non fidato**: Claude non ha strumenti e la sua risposta è solo una classificazione: può portare a un'archiviazione
nei limiti di §10, mai a un'eliminazione. Senza chiave API o senza rete il modulo funziona con le sole regole e con le domande.

## 8. Imparare
1. Ogni risposta si riduce a: categoria + tipo + caratteristica stabile (es. sito o parola del nome) → azione + destinazione.
2. Tre risposte uguali di fila → «Le bollette PDF vanno in Documenti › Bollette. Lo faccio da solo?». Una risposta diversa
   azzera il conto. Un «No» alla regola la fa riproporre solo dopo altre 10 risposte uguali [N]. «Più tardi» non conta.
3. In «Analizza e intervieni» una regola attiva può **solo spostare o archiviare**, verso una destinazione già configurata.
   **Mai eliminare**: tre «elimina» uguali rendono solo la proposta già compilata, ma il sì si chiede ogni volta. In
   «Analizza e proponi» la regola compila la proposta, il sì resta alla persona.
4. Ogni azione automatica compare nel riepilogo, con «Rimetti a posto». Rimettere a posto sospende la regola e chiede.
5. Impostazioni › Disco elenca le regole in parole semplici: sospendi, modifica, togli. Togliere una destinazione sospende
   le regole che la usano.

**Dove stanno le regole.** Sul PC, in `disco.json`: la **copia locale approvata è quella che comanda**, sempre.

**Memoria esterna, facoltativa.** Chi ha un proprio archivio di note raggiungibile via MCP può collegarlo: indirizzo HTTPS,
percorso della nota e token (nella cassaforte) si configurano. isola vi scrive una copia leggibile delle regole.
- Se la nota cambia da fuori, isola **non applica** il cambiamento: lo mostra e chiede conferma. Chi riesce a scrivere
  nella nota non può quindi muovere file.
- Su un altro PC le regole lette dalla nota arrivano tutte **sospese**, da confermare.
- Nella nota ci sono solo regole generali, mai nomi di file. Contiene i nomi delle cartelle di destinazione, e isola lo
  dice prima di collegarla [N].
- Quali azioni MCP servono e con quali versioni: contratto da scrivere al piano di I5, senza dipendere da un server
  preciso. Se la versione non coincide si rilegge e si chiede, non si sovrascrive.

## 9. Archiviare e verificare
1. Copia nella destinazione con nome `.parziale`, mai sopra un file esistente. Stesso nome e contenuto diverso → domanda.
2. Rilettura dalla destinazione, confronto SHA-256 con l'originale, rinomina, impronta salvata.
3. **In attesa delle altre copie** (A13): l'originale resta finché lo stesso file, con la stessa impronta, non sta su tante
   destinazioni quante scelte. Le altre copie le fa isola, oppure un programma già in uso: allora la destinazione «copia di
   sicurezza di …» si legge soltanto. Il programma deve solo aggiungere: se cancella ciò che manca all'origine, quella
   copia non conta.
4. Subito prima di togliere l'originale si ricontrolla tutto: che non sia cambiato, che le copie richieste ci siano ancora,
   sui volumi giusti e con la stessa impronta riletta. Poi Cestino. Se il volume non ha Cestino o il file è troppo
   grande per entrarci, **non si elimina** e si dice perché.
5. La proposta può offrire «Lascia un collegamento» (file `.lnk`, spento di serie). Niente link simbolici, che chiedono
   permessi speciali. A destinazione scollegata i file archiviati non si aprono, e la pagina lo dice.
6. **Spostare** sullo stesso disco: rinomina, mai sopra un file esistente, annotata nel registro.
7. **«Rimetti a posto»**: annulla lo spostamento, ripristina dal Cestino, o ricopia dalla destinazione se il Cestino è stato
   svuotato, con verifica. La copia archiviata resta. Non sovrascrive un file nato nel frattempo nello stesso posto.

Il Cestino **non libera subito spazio**: la proposta scrive «6 GB, liberi quando svuoti il Cestino» e a fine lavoro offre
di svuotare *solo* gli elementi messi dall'agente, con conferma. Un'interruzione a qualunque passo lascia l'originale intatto.

**Integrità**: un'impronta diversa con data e dimensione invariate = «file rovinato»; si propone di recuperarlo dalla
copia buona, senza sovrascrivere quella rovinata finché il recupero non è verificato. File sparito da una destinazione =
avviso, mai una cancellazione altrove.

## 10. Cosa si vede
Indicativo: **l'aspetto si approva su una bozza grafica prima del codice**, nello stile delle pagine esistenti. La bozza
comprende Impostazioni › Disco, con le destinazioni.
```
┌ Disco ─────────────────────────────── [Controlla ora] ┐
│ 92 GB liberi · 3 proposte · archivio verificato 24/12 │
├────────────┬──────────────────────────────────────────┤
│ Proposte 3 │ 4 video fermi da 8 mesi          4,4 GB  │
│ In attesa 1│ Archivia in «Archivio» › Video           │
│ Fatto    12│ [Sì] [No] [Più tardi]        [Vedi file] │
│ Regole    2│──────────────────────────────────────────│
│            │ 3 copie uguali di «esempio.pdf»          │
│            │ Tengo quella in Documenti                │
│            │ [Sì] [No] [Più tardi]        [Cambia]    │
└────────────┴──────────────────────────────────────────┘
```
- Ordine: prima lo spazio in esaurimento, poi per GB. Al più 10 proposte alla volta; i file simili si raggruppano.
- Ogni proposta dice dove va il file, e «Cambia» permette di scegliere un'altra destinazione per quella volta.
- **Modalità** (A16), sempre scritta in pagina:
  - **Analizza e proponi**, quella di partenza: cerca, classifica e propone. Nulla si muove senza un «Sì».
  - **Analizza e intervieni**: esegue da solo **solo** spostamenti sullo stesso disco e archiviazioni con le copie
    scelte, mai meno di due, verificate, verso una destinazione configurata, quando il file è riconosciuto da una regola attiva, da una regola
    fissa o da Claude con sicurezza alta [N]. Tutto il resto resta una proposta: eliminazioni, doppioni, versioni, casi
    dubbi. Per attivarla serve una conferma che elenca cosa farà da sola [N].
  - In entrambe: cartelle nel cloud e doppioni nelle destinazioni di rete solo segnalati, riepilogo e «Rimetti a posto».
  - Al passaggio da «proponi» a «intervieni» le proposte già aperte non partono da sole [N].
- «No» = non riproporre finché il file non cambia. «Più tardi» = tra 7 giorni [N].
- Un «Sì» che elimina ripete quanti file e quanti GB prima di partire.
- Un permesso di Claude passa sopra la pagina e questa si sospende (PR §1.6).

**Tipi di avviso nuovi** (H2, tipo esplicito)
| Tipo | Regola predefinita |
|---|---|
| Proposte del disco | Solo Coda, un solo riepilogo per giro |
| Spazio in esaurimento (soglia di §5 bis) | Pillola e Windows · 20 s, al più una volta al giorno |
| Archivio: file rovinato, o destinazione ferma da troppo | Pillola e Windows · 20 s |

I nomi dei file non compaiono nelle notifiche di Windows, solo dentro isola.

## 11. Convivenza con ciò che c'è sul PC
- Il modulo non disattiva e non modifica attività pianificate, programmi di backup o script della persona.
- I file di compilazione stanno nei repository, che si saltano: per l'agente non esistono.
- Sensore memoria di Windows: resta; può svuotare il Cestino dopo un certo tempo, quindi «Rimetti a posto» ha quel limite.
- L'agente può leggere l'esito di un backup esistente, se la persona indica dove; il formato si fissa al piano.

## 12. Dati su disco
In `<dati locali>`, scrittura atomica, campo `extra` (PR §1.7):
- `disco.json`: configurazione (§5 bis), proposte aperte, conteggi, regole approvate;
- `disco-registro.jsonl`: ogni azione (quando, da, a, byte, impronta, chi l'ha decisa), conservato 12 mesi [N];
- indice di impronte, ricostruibile da zero; il formato è del costruttore.

**Eccezione dichiarata a PR §1.5**: questi file contengono nomi e percorsi, perché servono a rimettere a posto. Il
divieto resta intero per `diagnosi.log`, `Debug` e notifiche: solo contatori, tipi ed esiti.

## 13. Decisioni precedenti superate
| Prima | Ora |
|---|---|
| PR §6.6: percorsi UNC e di rete rifiutati | Resta per Documenti. Il **solo motore** accede alle **condivisioni indicate in configurazione** come destinazioni, in sola lettura quelle segnate come copia di sicurezza. Ogni altro UNC è rifiutato; confronto sul percorso risolto, non sul testo |
| PR §1.4: elenco chiuso degli host | Si aggiunge, solo se configurato, l'host della memoria esterna: HTTPS, certificato valido, nessun reindirizzamento, solo la chiamata MCP |
| PR §1.3: nomi chiusi della cassaforte | Si aggiunge `disco.memoria` |
| PR §3.4: elenco dei tipi di avviso | Tre tipi nuovi (§10) |

Le credenziali delle condivisioni restano a Windows: isola non le chiede e non le salva.

## 14. Modello delle minacce (sintesi, STRIDE)
| Minaccia | Difesa |
|---|---|
| Nota delle regole alterata nella memoria esterna | la copia locale comanda, ogni cambiamento si conferma (§8) |
| Configurazione alterata (destinazione ostile, esclusa tolta) | ogni protezione ridotta fuori da isola resta sospesa (§5 bis); illeggibile = modulo fermo; vietate di sistema fisse nel codice; il motore ricontrolla da sé |
| Nome o contenuto di un file con istruzioni per Claude | nessuno strumento, risposta a elenchi chiusi; al peggio un'archiviazione nel posto sbagliato, reversibile (§7, §10) |
| Collegamento o giunzione che porta fuori dal perimetro | non si seguono; ricontrollo sul file aperto subito prima dell'azione |
| File cambiato fra proposta e azione | impronta ricontrollata; se diversa la proposta decade |
| Comando falso al motore | solo stdin del processo figlio; il motore ricontrolla da sé perimetro e destinazioni |
| Host SMB falso che raccoglie credenziali | solo le condivisioni configurate, nessun percorso di rete preso da file o risposte |
| Dati personali fuori dal PC | solo metadati in A, contenuto solo dalle cartelle autorizzate in B, elenco «mai a Claude» |
| Ransomware o cancellazione di massa sul PC | l'agente non propaga mai cancellazioni; molti file cambiati insieme → si ferma e avvisa |
| Due copie che in realtà sono una | dispositivi confrontati, non percorsi, e ricontrollati prima di togliere l'originale; nel dubbio si conta una (§5 bis, §9) |
| Azione contestata | registro completo con «Rimetti a posto» |

Un programma ostile che gira con lo stesso utente resta fuori portata, come in M3 §5. Revisione finale con una lente di
sicurezza esplicita (OWASP ASVS per le parti applicabili).

## 15. Costo e prove
- A riposo valgono le soglie di PR §1.2; il motore non è in esecuzione. Durante un giro: al più **150 MB** di RAM [N], letture
  a blocchi, elenco dei file su disco e non tutto in memoria.
- Effetti veri (Cestino, copie, SMB, avvio del processo, rete) dietro un'interfaccia con un finto. Le prove automatiche
  usano solo cartelle temporanee e server finti, **mai** file, condivisioni o servizi veri.
- Prove obbligatorie: interruzione a ogni passo dell'archiviazione senza perdere l'originale; giunzioni; nomi lunghi o
  strani; file cambiato in corsa; destinazione che sparisce a metà; nota alterata che non muove nulla; nessuna strada che
  elimini senza conferma, in nessuna modalità; nessun contenuto inviato da una cartella non autorizzata.
- **Prove del generico** (A18): configurazione vuota, illeggibile o alterata; disco scambiato dietro la stessa lettera;
  destinazione nel cloud sullo stesso disco; nessuna destinazione; una sola destinazione locale; sola rete; due
  destinazioni sullo stesso dispositivo; 1, 2 e 3 copie; cartelle di Windows spostate altrove; Windows in un'altra lingua.
- **Dal vivo, nel test finale unico**: un giro in «Analizza e proponi», poi un archivio vero con le copie richieste,
  «Rimetti a posto», passo B su documento, foto e video, un giro in «Analizza e intervieni», consumo durante un giro.

## 16. Dipendenze e fette
Va dopo F6 e prima di H5. `api-messaggi` e la chiave API normale, previsti in H5.1, si costruiscono in I4 e H5 li riusa.
Servono da isola cassaforte (H3.1) e F6. Nessun servizio esterno è necessario.

| Fetta | Contenuto |
|---|---|
| I1 | motore, protocollo, perimetro, scansione, doppioni e versioni: **sola lettura** |
| I2 | modulo, pagina e **configurazione** (dopo la bozza grafica), avvisi, Sì / No / Più tardi, spostamenti sullo stesso disco, Cestino e registro |
| I3 | destinazioni su altri dischi e di rete, copie richieste, «solo nel cloud», integrità, «Rimetti a posto» dall'archivio |
| I4 | `api-messaggi` e chiave (da H5.1), Claude passi A e B, cartelle autorizzate, foto e video, «Analizza e intervieni» |
| I5 | regole imparate e memoria esterna facoltativa |

## 17. Lasciato al costruttore
Formato dei messaggi e dell'indice; lettura delle versioni dei programmi installati; estrazione del testo dai PDF (crate
motivato); soglia di «raccolta sovrapposta», purché regolabile; modello di Claude. **Da verificare al piano**: API del
Cestino e come sapere in anticipo se un file ci entra; come riconoscere il dispositivo fisico di un percorso; cartelle
note di Windows; rilevamento dell'inattività; attributi dei file solo-cloud di servizi diversi da OneDrive.
