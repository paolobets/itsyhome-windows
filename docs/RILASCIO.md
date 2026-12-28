# Pubblicare isola (v3)

Per chi pubblica. Chi usa isola trova quello che serve nel [README](../README.md) e nel `LEGGIMI.txt` dello zip.

**A oggi non c'è nessun rilascio v3 e la chiave di firma non esiste ancora**: finché l'elenco in `crates/aggiornamento/src/chiavi.rs` è vuoto, `rilascia`, `pubblica` e `verifica` si fermano subito e isola non si aggiorna da sola.

Lo strumento è `isola-firma` (`crates/firma-rilascio`). Non si distribuisce. Si compila dal commit che si rilascia:

```powershell
cargo build --release --locked -p firma-rilascio --target-dir "$env:TEMP\isola-firma-build"
& "$env:TEMP\isola-firma-build\release\isola-firma.exe"
```

## Prima della chiave vera: la console, a mano

Le prove automatiche usano una console finta. Con un file di prova, da buttare subito dopo, in **Windows Terminal** e poi nella **console classica** (`conhost.exe`), lancia `isola-firma genera-chiave --file <cartella fuori dal repository>\prova.cifrata` e guarda che:

1. mentre scrivi la frase non si veda niente, nemmeno asterischi;
2. con due frasi diverse non nasca nessun file;
3. con Ctrl+C alla prima domanda, e poi alla seconda, il programma finisca, non nasca nessun file, e nella stessa finestra quello che scrivi si veda di nuovo;
4. lo stesso con Ctrl+Interr (Ctrl+Pausa);
5. con due frasi uguali il file nasca; una seconda volta, sullo stesso file, si rifiuti di sovrascriverlo.

Cancella i file di prova. Le righe per `chiavi.rs` che hanno stampato non vanno incollate da nessuna parte.

## La chiave, una volta sola

1. `isola-firma genera-chiave`. La frase ha almeno 16 caratteri, **senza accenti**: solo lettere, cifre, spazi e segni che si trovano su ogni tastiera.
2. **Copia il file** `%APPDATA%\isola-firma\chiave.cifrata` su una chiavetta USB, e tienila altrove. Senza il file o senza la frase non si firma più niente: chi ha già isola dovrebbe reinstallarla a mano.
3. Incolla in `chiavi.rs` la riga stampata, e fai un commit. Solo la chiave pubblica entra nel repository.

Per cambiare chiave: `genera-chiave --file <altro file>`, la nuova riga (vecchia e nuova insieme) in un rilascio firmato ancora con la vecchia, e solo dopo si firma con la nuova. Isola ne ammette due.

## Un rilascio

1. Sul ramo `v3-assistente` porta la versione nel `Cargo.toml` di `assistente` (e in `Cargo.lock`).
2. Nel `CHANGELOG.md` aggiungi la sezione `## [3.X.Y] - AAAA-MM-GG`. **Subito sotto il titolo** ci va un capoverso di testo semplice, al più 500 caratteri: è quello che isola mostra. Tutta la sezione diventa la pagina del rilascio.
3. Commit, push, e aspetta che `v3-build.yml` sia verde su quel commit.
4. Ricompila `isola-firma` da quel commit, e chiudi gli altri lavori nel repository.
5. `isola-firma rilascia 3.X.Y`. Controlla tutto, compila da zero in una cartella temporanea, chiede la frase, firma, verifica, crea il tag **solo in locale** e una **bozza** su GitHub.
6. Guarda la bozza su GitHub. Prova lo zip su un PC, se puoi.
7. `isola-firma pubblica 3.X.Y`. Chiede di scrivere la versione, riscarica la bozza, la verifica, spinge il tag e pubblica. «Latest» resta la v2.1.2, che serve a chi usa ItsyHome v2; si sposta solo con `--rendi-latest`.
8. Guarda che `verifica-rilascio.yml` sia verde. Se è rosso, o se non è partito, lancia `isola-firma verifica v3.X.Y` e, se non torna, ritira il rilascio.

### Se qualcosa si ferma a metà

- `rilascia` toglie da solo il tag locale, il worktree e i file temporanei. Una bozza a metà su GitHub no: si cancella dalla pagina dei rilasci.
- **Con Ctrl+C o a finestra chiusa non toglie niente.** Possono restare una cartella `isola-firma-…` in `%TEMP%` (il giro dopo la nomina), un worktree (`git worktree list`, poi `git worktree remove <cartella>`), e il tag locale (`git tag -d v3.X.Y`, solo se su GitHub non c'è la sua bozza).
- `pubblica` si può ripetere. Se il tag è già su GitHub e la bozza no, il tag non si spinge di nuovo.

### Che cosa resta scoperto

- Fra l'ultima lettura della bozza e la pubblicazione passano uno o due secondi, e chi avesse accesso al repository su GitHub potrebbe cambiare un file anche dopo. Isola verifica sempre la firma e rifiuterebbe quei file; **chi installa a mano dallo zip no**. Per questo la verifica si può ripetere in ogni momento.
- La verifica su GitHub usa il codice del tag: trova gli errori, non difende da chi controllasse il repository. Da quello difende la chiave, che su GitHub non c'è.
- Gli eseguibili possono contenere percorsi della cartella utente di chi compila (quelli delle dipendenze in `.cargo`). Se il nome utente non deve essere pubblico, compila da un utente con un nome neutro.

## Ritirare un rilascio

Riportarlo in bozza o cancellarlo da GitHub **non basta**:

- ferma solo le isole **aperte**, e solo al loro prossimo controllo (fino a 4 ore dopo);
- chi l'ha già scaricato e pronto, e spegne isola o il PC prima di quel controllo, **lo installa all'avvio dopo**;
- a chi l'ha già installato non cambia niente.

**Il rimedio vero è pubblicare una versione più alta**, corretta: ritira, correggi, e rilascia subito la successiva. Il numero di un rilascio ritirato non si riusa mai.
