# isola — Focus + Musica (design)

Data: 11/12/2026 · Ramo: `v3-assistente` · Riferimenti: spec generale `2026-11-13-assistente-isola-design.md`,
spec del ridisegno `2026-11-20-assistente-ridisegno-design.md` (contratto dei moduli §5.10, pillola §5.8, fette §8),
confronto `.superpowers/ux/twocode-confronto-2026-12-05.md` (§5 Musica, §6 Focus).

## 1. Perché

Dopo il giro grafico (chiuso l'11/12) Paolo ha messo in coda **Focus + Musica**. La Musica serve a vedere cosa suona sul
PC e a intervenire senza aprire l'app che suona. Il Focus serve a concentrarsi al PC: Paolo vuole **la stessa funzione
di TwoCode** («in linea alle mie necessità, compresi i blocchi»), con il guardiano come **pausa gentile**, non come
blocco vero. Sono i primi moduli nuovi dopo i quattro di F1: collaudano l'interfaccia comune dei moduli prevista da F7.

## 2. Obiettivi, non obiettivi, anti-obiettivi

**Obiettivi**
- Musica: titolo, artista, app, copertina e avanzamento di ciò che suona in qualsiasi app che lo dichiara a Windows;
  avvia/pausa e volume dall'isola.
- Focus: timer con quattro modalità (Lavoro, Studio, Sonno, Gioco) che accendono ciò che deve tacere; guardiano che
  ferma per un respiro quando apri un sito o un'app che distrae.
- Interfaccia comune dei moduli (`trait Modulo`, fetta F7 della spec del ridisegno) costruita e collaudata dalla Musica.

**Non obiettivi** (decisi da Paolo)
- Brano precedente/successivo, salto nel punto, gesti di lato: non chiesti.
- Volume della sola app che suona: si usa il **volume del PC** (scelta A).
- Isola divisa (TwoCode): la Musica segue la **regola di oggi** della pillola (scelta A).
- Musica su Mac e Linux; guardiano e pausa della musica fuori da Windows.
- Blocco vero (chiudere app, file `hosts`, estensioni del browser): il guardiano è una pausa.
- Spotify (dispositivi, testi, colore della copertina), onda dal suono vero, trofei di TwoCode.

**Anti-obiettivi** (renderebbero il lavoro un fallimento anche se funziona)
- Appesantire isola a riposo: la soglia di leggerezza della spec generale vale anche qui (§8).
- Registrare cosa apri o cosa ascolti: su disco vanno solo configurazione e conteggi del giorno.
- Un guardiano che si può confondere con un attacco o che ruba il fuoco senza motivo: compare solo per una finestra in
  primo piano che corrisponde alla lista, mai sopra un permesso di Claude.

## 3. Vincoli

- Rust + Slint con Skia software (pillola, pannello); nessuna WebView nuova.
- Solo API documentate (regola di progetto: prima la documentazione Microsoft, poi il codice, con le pagine lette citate
  in testa al modulo come in `sistema::non_disturbare`).
- Windows: dipendenza `windows` già presente (0.62.2); servono le feature WinRT per il servizio media
  (`Media_Control`, `Storage_Streams` per la copertina). Nessuna nuova dipendenza di crate se evitabile.
- Le regole di sicurezza del permesso (spec del ridisegno §7) non cambiano: un permesso bloccante passa sempre, anche
  durante il Focus e anche sopra il velo del guardiano.
- Ogni fetta lascia isola completa, test e CI verdi sui tre sistemi, CHANGELOG aggiornato, prova dal vivo con Paolo
  prima di chiuderla; push solo col suo ok.

## 4. Approcci considerati

1. **Una specifica, tre fette** (scelto): G1 interfaccia comune + Musica; G2 Focus (timer, modalità, pagina); G3
   guardiano, preceduto dalla prova di misura del velo. Il Focus dipende dalla Musica (pausa della musica) e dalla stessa
   interfaccia: deciderle insieme evita di farlo due volte.
2. **Due specifiche separate**: scartato, il Focus rimanderebbe decisioni già prese qui (interfaccia, pausa musica).
3. **Focus per primo**: scartato, dovrebbe inventare da solo l'interfaccia e lascerebbe in sospeso la pausa della musica.

Approccio scelto da Claude dopo che Paolo ha detto «procedi».

## 5. Musica (fetta G1)

### 5.1 Comportamento
- **Fonte**: il servizio media di Windows (`GlobalSystemMediaTransportControlsSessionManager`), sessione **corrente**
  secondo Windows (l'ultima toccata). Nessun elenco delle sessioni.
- **Dati**: titolo, artista, nome dell'app, stato (in riproduzione / in pausa / fermo), posizione e durata quando l'app
  li dichiara, copertina. Copertina letta **solo al cambio del brano**, ridotta subito a una miniatura piccola (lato
  ~64 px fisici) e tenuta solo in memoria.
- **Comandi**: avvia/pausa (alla sessione corrente); volume = **volume del PC** già esistente (`sistema::volume`, stessa
  rotella e stesso cursore della barra).
- **Assenza ≠ zero**: nessuna sessione → card «Niente in riproduzione»; app senza durata → niente linea di avanzamento,
  mai una linea finta.

### 5.2 Card in Panoramica (nessuna pagina: `impianto` = None)
```
┌ Musica ──────────────────────┐
│ Bohemian Rhapsody        [⏸] │
│ Queen · Spotify              │
│ ━━━━━━━○──────               │
└──────────────────────────────┘
```
- Titolo = brano, `sec` = «artista · app»; azione della carta = avvia/pausa (icona ▶/⏸); `misura` 0..1 =
  avanzamento, solo se l'app dichiara la durata.
- **Niente testo a cronometro e niente volume nella carta** *(scelta di Claude dopo il controllo del costruttore; la
  bozza mostrata a Paolo aveva «2:41 / 5:55» e un cursore del volume)*. Motivo: la regola già testata
  `carte_senza_ridisegno_al_secondo` (giro grafico 1B) vieta cronometri e `Timer` nelle carte per leggerezza, e la carta
  (182 × 108) ha posto per etichetta, titolo e una riga. Il volume del PC resta nella barra del pannello (stesso
  controllo) e con la rotella sulla pillola. La `misura` si aggiorna al più ogni pochi secondi e solo a pannello aperto e
  carta visibile; la `misura` entra nel `Riassunto` come previsto dalla spec del ridisegno §5.10.
- Clic sul corpo della card → porta in primo piano l'app che suona.
- In pausa la card resta col brano fermo e ▶; dopo qualche minuto senza nulla che suona torna «Niente in riproduzione».

### 5.3 Pillola
- Attività come le altre (regola della spec del ridisegno §5.8): la **copertina** (miniatura) prende il posto
  dell'icona del modulo; senza copertina, l'icona. `r0` = titolo del brano accorciato; linea di avanzamento quando c'è la
  durata. Nessun cronometro al secondo.
- Precedenza: permesso bloccante → attenzione nuova → fatto → attività del **primo modulo nell'ordine dell'utente** (vedi
  §6, decisione di Paolo dell'11/12); le altre attività in «+N».
- In pausa: dopo qualche secondo l'attività sparisce e la pillola torna a riposo.
- In attività della Musica il clic si divide in due zone *(come proposto a Paolo e approvato)*: copertina = avvia/pausa;
  resto della pillola = apre il pannello come oggi. La copertina è un bersaglio di fuoco a sé con nome per Narrator
  («Pausa, Bohemian Rhapsody»). Rotella = volume del PC (già oggi).

### 5.4 Piattaforme
Solo Windows. Su Mac e Linux il modulo **non esiste** (non compare nel dock, in Panoramica, nella ricerca, nelle
Impostazioni). Linux (MPRIS) potrà arrivare più avanti.

## 6. Interfaccia comune dei moduli (fetta G1, con la Musica)

La spec del ridisegno (§5.10, F7) prevede un `trait Modulo` con avvia/ferma/riassunto/azione/cerca/pagina. G1 lo
introduce con la Musica come primo utente; i quattro moduli di F1 **non** vengono riscritti in questa fetta (restano
funzioni pure sopra `Ponte`), salvo ciò che serve perché `Registro`, dock, ricerca e Impostazioni › Moduli accettino un
modulo che esiste solo su alcuni sistemi.
- `moduli::MODULI` oggi è un array fisso di 4 `Identita`: diventa l'elenco dei moduli **disponibili sul sistema**
  (la Musica solo su Windows, il Focus ovunque).
- **Ordine predefinito**: Agenti, Focus, Musica, Casa, PC, Collegamenti *(Agenti → Focus → Musica deciso da Paolo
  l'11/12; il resto invariato)*. Una configurazione salvata con i 4 moduli di oggi mantiene il suo ordine e riceve Focus
  e Musica subito dopo Agenti.
- **L'arbitro segue l'ordine dell'utente** (decisione di Paolo dell'11/12, scelta A): oggi `arbitro::scegli` usa
  l'ordine fisso di `MODULI` (passo 4); passa all'ordine del `Registro`. Così durante un Focus la pillola mostra il
  timer con «+1» per la musica, e chi vuole il brano davanti sposta Musica più su.
- Avvia/ferma: il modulo parte solo se attivo nella configurazione e si ferma (liberando osservatori e thread) quando lo
  si disattiva. **G1 costruisce solo l'interruttore attivo/spento per modulo** (campo `attivo` in `ConfigModulo`, in
  Impostazioni › Moduli ridotta a questo) *(scelta di Claude)*; il resto della sezione di F6 (ordine con frecce e
  trascinamento, «nella pillola», regole) resta in F6. L'ordine si cambia come oggi. **Musica e Focus sono attivi al
  primo avvio** *(scelta di Claude: a riposo costano solo l'ascolto degli eventi, misurato in chiusura di fetta)*.
- Il modulo di prova resta per i test con 5+ moduli (F6).
- Con 6 moduli (Agenti, Casa, PC, Collegamenti, Musica, Focus) il dock arriva al limite di 6 della spec del ridisegno:
  il builder verifica che F6 (griglia a pagine, «Tutte le app») non serva ancora o lo segnala.

## 7. Focus (fetta G2)

### 7.1 Modalità
| Modalità | Durata predefinita | Blocca distrazioni | Solo Claude disturba | Musica resta accesa | Altro |
|---|---|---|---|---|---|
| Lavoro | 50 min | sì | sì | sì | |
| Studio | 25 min | sì | sì | sì | |
| Sonno | fino alle 7:00 | no | sì | no | |
| Gioco | 120 min | no | sì | sì | nasconde la pillola |

Tutti i valori sono modificabili per modalità e si salvano nella configurazione locale.

### 7.2 Pagina Focus (impianto Elenco + dettaglio)
```
┌ Focus ────────────────────────────────────────────┐
│ ▸ Lavoro    │  42:10                  [Pausa][Stop]│
│   Studio    │  ⛨ Blocca YouTube, Reddit +2    [●] │
│   Sonno     │  🔔 Solo Claude ti disturba      [●] │
│   Gioco     │  ♪ La musica resta accesa       [○] │
│             │  oggi: 3 pause · 2 volte indietro    │
└─────────────┴──────────────────────────────────────┘
```
- Sinistra: le quattro modalità. Destra: tempo grande (mono), Start; in corsa Pausa, +5 min, Stop.
- Minuti con la rotella sul tempo (5 min a scatto; Sonno ha un'ora di fine, non minuti).
- I tre interruttori valgono per la modalità scelta e non si cambiano mentre corre.
- In fondo i conteggi di oggi del guardiano.
- **Composizione** *(scelta di Claude)*: nessun componente per un solo modulo (regola del ridisegno §5.6). A sinistra
  l'elenco dell'impianto; a destra il dettaglio si compone con pezzi esistenti: numero grande mono (come in Misure),
  pulsanti del guscio, righe-interruttore (come in Comandi). Se serve un tipo di dettaglio nuovo, nasce condiviso
  («dettaglio con valore e interruttori») e va motivato nel piano. Il tempo grande ridisegna al secondo solo a pagina
  aperta e timer in corsa.
- Card in Panoramica, **senza cronometro** (regola delle carte): fermo → titolo «Focus pronto», `sec` = «Lavoro ·
  50 min»; in corsa → titolo = modalità, `sec` = «fino alle 15:42» (testo fisso, cambia solo con +5 min o pausa); in
  pausa → «in pausa». Azione = Start/Stop.

### 7.3 Cosa fa una modalità all'avvio, e allo Stop
- «Solo Claude disturba» → accende Non disturbare (`NonDisturbare`, nuova fonte «Focus» accanto a manuale, Windows e
  schermo intero; passa solo il bloccante).
- Musica spenta → pausa della sessione corrente (solo Windows; se il modulo Musica è disattivato, nulla).
- Gioco → la pillola va in **ritirata** (linea in alto, `sistema::ritirata`) fino alla fine *(scelta di Claude: dei due
  meccanismi esistenti è quello da cui un permesso bloccante esce da solo, come vuole §3; il nascondimento totale dello
  schermo intero resta legato allo schermo intero)*.
- Blocca distrazioni → accende il guardiano per la durata.
- Allo Stop, alla fine o all'uscita da isola tutto torna **com'era prima** (non spegnere ciò che l'utente aveva già
  acceso da sé). La musica messa in pausa **non** riparte da sola *(scelta di Claude: farla ripartire a sorpresa è
  peggio che lasciarla ferma)*.

### 7.4 Pillola e fine
- In corsa: attività «Lavoro · 42:10» con la regola di oggi; cronometro ridisegnato solo se mostrato e visibile.
- Alla fine: «fatto» verde acqua «Focus finito» (meccanismo dei fatti di F4). Fermato a mano: nessun «fatto».
- Il timer sopravvive al riavvio di isola: si salva l'ora di fine (o il tempo rimasto in pausa).

### 7.5 Piattaforme
Timer, modalità, Non disturbare e nascondimento ovunque. Pausa della musica e guardiano solo Windows: fuori da Windows
l'interruttore «Blocca distrazioni» non compare.

## 8. Guardiano (fetta G3)

### 8.1 Comportamento (come TwoCode)
- Guarda **solo** titolo e programma della finestra in primo piano, al cambio (gancio esistente
  `sistema::primo_piano`, `EVENT_SYSTEM_FOREGROUND`), e solo mentre il guardiano è acceso.
- Corrispondenza: un **sito** conta solo dentro un browser (dal titolo della scheda, tolto il nome del browser); un'**app**
  dal nome del programma. Lista: YouTube, TikTok, Instagram, X, Reddit, Facebook, Netflix, Twitch, Discord + parole
  dell'utente (≥ 2 caratteri, separate da virgola).
- Alla corrispondenza: **velo** su tutto lo schermo del monitor della finestra, card al centro con gli occhi
  dell'isola, «Stai aprendo YouTube», cerchio del respiro (inspira metà tempo, espira l'altra metà).
  - «Torna indietro» (fuoco iniziale, anche Invio ed Esc) → la finestra viene ridotta a icona, occhi contenti.
  - «Apri comunque» si abilita dopo il respiro (3, 5 o 10 s) → per 5, 15 o 30 min quel sito/app non viene più fermato.
- X si riconosce solo dal suffisso del titolo « / X» o dalla parola «twitter», come TwoCode; le parole dell'utente
  cercano il testo nel titolo (siti) o nel nome del programma (app) *(scelta di Claude)*.
- Non richiede due volte la stessa voce entro 2,5 s (la finestra sfarfalla mentre si apre).
- **Mai sopra un permesso di Claude** *(scelta di Claude)*: se arriva un permesso bloccante col velo aperto, il velo si
  chiude senza scelta (non conta né «indietro» né «comunque») e la pillola mostra il permesso; la prossima volta che
  quella finestra torna in primo piano il guardiano la ferma di nuovo. Il velo non si apre mentre un permesso bloccante
  è in attesa: si aspetta che sia risolto.
- **Fuoco della tastiera**: il velo prova a prendere il primo piano. Windows può rifiutarlo (blocco del primo piano):
  la prova di misura §8.2 verifica se lo ottiene. Se non lo ottiene in modo affidabile, il velo si usa col mouse e con
  Narrator, senza Invio/Esc, e lo si annota nel piano *(scelta di Claude)*.

### 8.2 Velo e misura (prima di costruire)
Il velo è una finestra Slint trasparente a schermo intero, **creata solo alla corrispondenza e distrutta alla scelta**.
Prima della fetta si fa una **prova di misura** (spike, da buttare) come quelle del 13/11: RAM e CPU a riposo prima,
durante il velo (anche su 4K) e entro pochi secondi dopo la chiusura. Criteri: a riposo isola torna al valore di
partenza (tolleranza della spec generale); il picco durante il velo si riporta a Paolo con i numeri. La prova verifica
anche se il velo ottiene il fuoco della tastiera sopra un browser appena aperto (§8.1). Se il picco o il
ritorno non sono accettabili, si torna a Paolo prima di costruire (l'alternativa scartata era la card nella pillola,
senza velo).

### 8.3 Impostazioni › Focus
Interruttore «Guardiano sempre acceso» (oltre che durante le modalità con «Blocca»), lista dei siti/app con caselle,
parole proprie, durata del respiro 3/5/10 s, «Apri comunque» per 5/15/30 min.

### 8.4 Dati
Su disco solo: configurazione del Focus e del guardiano, ora di fine del timer, **conteggi di oggi** (fermate, tornato
indietro, aperto comunque), azzerati al cambio di giorno. Mai titoli, siti o app aperti. Niente rete.

## 9. Leggerezza

- A riposo (Musica attiva senza nulla che suona, Focus fermo, guardiano spento): stessa soglia delle fette precedenti
  (spec del ridisegno, misure di chiusura nel CHANGELOG). Il servizio media si ascolta con gli eventi di Windows, non
  con un timer; l'avanzamento si ricalcola solo se mostrato e visibile.
- Ogni fetta chiude con le misure di RAM e CPU nel CHANGELOG, come F1–F5.

## 10. Lasciato al builder

- Nomi dei tipi, dei file e dei moduli Rust; forma esatta del `trait Modulo` entro §6.
- Come il volume entra nella card della Musica (§5.2).
- Icone Musica e Focus (stile della spec del ridisegno, SVG su griglia 24).
- Tempi esatti di «qualche secondo» e «qualche minuto» in §5.2–5.3, da annotare nel piano.
- Testi definitivi entro i limiti del contratto (titolo ≤ 15, `sec` ≤ 22, `r0` ≤ 24).
- Ordine dei task dentro ogni fetta.
