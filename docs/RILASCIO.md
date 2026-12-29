# Pubblicare isola (v3)

Per chi pubblica. Chi usa isola trova quello che serve nel [README](../README.md) e nel `LEGGIMI.txt` dello zip.

**A oggi non c'è nessun rilascio v3 e la chiave di firma non esiste ancora**: finché l'elenco in `crates/aggiornamento/src/chiavi.rs` è vuoto, `rilascia`, `pubblica` e `verifica` si fermano subito e isola non si aggiorna da sola.

Lo strumento è `isola-firma` (`crates/firma-rilascio`). Non si distribuisce. Si compila dal commit che si rilascia:

```powershell
cargo build --release --locked -p firma-rilascio --target-dir "$env:TEMP\isola-firma-build"
& "$env:TEMP\isola-firma-build\release\isola-firma.exe"
```

## Prima della chiave vera: la console, a mano

Le prove automatiche usano una console finta. Con un file di prova, da buttare subito dopo, in **Windows Terminal** e poi nella **console classica** (`conhost.exe powershell.exe`), lancia `isola-firma genera-chiave --file <cartella fuori dal repository>\prova.cifrata` e guarda che:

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

Isola guarda le tre versioni più alte, dalla prima: chi **salta il rilascio di passaggio** non riconosce quelli firmati con la nuova, e quando il passaggio non è più fra le tre deve reinstallare a mano. Fra il rilascio con le due chiavi e il primo firmato solo con la nuova lascia passare tempo, almeno qualche settimana, e scrivilo nelle note.

### Se la chiave è rubata

Vale se qualcuno può avere **il file e la frase**, anche solo nel dubbio. Aggiungere una chiave nuova non basta: finché la vecchia è in `chiavi.rs`, isola accetta anche ciò che firma chi l'ha presa.

1. **Blocca l'account GitHub**: cambia la password, chiudi le altre sessioni, revoca token, chiavi SSH e applicazioni, controlla l'accesso in due passaggi e chi può scrivere nel repository.
2. **Ritira i rilasci che non hai fatto tu** (vedi in fondo), e guarda ogni file di quelli buoni con `isola-firma verifica`: anche un rilascio vecchio può essere stato sostituito. Una firma buona non basta più, e nemmeno il commit che stampa: chi ha la chiave ci scrive quello che vuole. **Confronta le impronte** con quelle che hai conservato (vedi «Un rilascio»); se di un rilascio non le hai, ritiralo.
3. **Su un PC di cui ti fidi**, da qui in poi per tutto: creare la chiave, compilare, firmare. Portaci il file della chiave vecchia, che serve ancora una volta; `git` e `gh` vanno ricollegati, dopo le revoche del punto 1; e rifai lì i confronti del punto 2. `genera-chiave --file <altro file>`, con una frase mai usata.
4. **Il rilascio d'emergenza: una versione più alta di ogni rilascio falso, con la sola chiave nuova in `chiavi.rs`, firmata ancora con la vecchia.** Chi la installa non accetta più niente dalla chiave rubata. In un commit solo, insieme alla versione e al CHANGELOG (vedi «Un rilascio»; le note le legge chi aggiorna: di' lì di reinstallare a mano se qualcosa non torna):
   - in `crates/aggiornamento/src/chiavi.rs` lascia **soltanto** la chiave nuova. La riga stampata da `genera-chiave` tiene anche la vecchia: toglila;
   - in `crates/firma-rilascio/src/passaggio.rs` scrivi quella versione e la chiave **pubblica** vecchia, coi numeri appena tolti: `pub const PASSAGGIO: Passaggio = Some((Versione { maggiore: 3, minore: X, correzione: Y }, [0x…]));`. Se in `chiavi.rs` ce n'erano due, è quella che riconoscono **tutte** le isole installate, di solito la prima. Se è stata rubata l'altra, si firma lo stesso con questa.

   Poi push, CI verde, `isola-firma` ricompilato da lì e `isola-firma rilascia 3.X.Y --file <la chiave vecchia>`. Vale per quella versione soltanto, e non si può firmare con la chiave nuova: le isole installate la rifiuterebbero. Lo strumento avvisa prima di chiedere la frase.
   **Copia le sei impronte che `rilascia` stampa**, e prova lo zip: da questa versione non si torna a quella di prima, che è firmata con la vecchia.
   Poi `isola-firma pubblica 3.X.Y`: prima della conferma mostra le impronte dei file su GitHub. **Conferma solo se sono le stesse.** La firma qui non basta, e nemmeno `verifica` e `verifica-rilascio.yml` verdi: dicono che ha firmato la chiave vecchia, e lo sa fare anche chi l'ha presa.
   A pubblicazione fatta, e di nuovo nei giorni dopo, lancia `isola-firma verifica v3.X.Y` e confronta ancora le sei impronte.
5. **Avvisa di reinstallare a mano** dalla pagina del progetto: scaricare lo zip nuovo, chiudere isola, sostituire i file.
6. Al commit dopo rimetti `PASSAGGIO` a `None`: dal rilascio dopo si firma con la nuova (`rilascia … --file <la chiave nuova>`: nel posto predefinito c'è ancora la vecchia). Per ricontrollare quello d'emergenza usa lo strumento compilato dal suo tag. Isola guarda solo le tre versioni più alte: dopo tre rilasci firmati con la nuova, chi era spento non trova più quello d'emergenza e deve reinstallare a mano. Aspetta qualche settimana, se puoi.
7. **Tieni il file vecchio e la sua frase** finché il rilascio d'emergenza non è confermato buono e diffuso: se ha un difetto, chi ha ancora solo la chiave vecchia ne può ricevere un altro solo così. Chi ha già il primo rifiuta il secondo: per tutti e due serve poi una versione più alta, firmata con la nuova. Distruggerli prima non toglie niente a chi li ha presi.

**Che cosa non si recupera:**

- chi ha già installato un falso. Quel programma ha girato come il suo utente e può aver tolto gli aggiornamenti, o cambiato altro: a lui serve reinstallare, e trattare il PC come compromesso;
- chi non riceve la versione del punto 4, perché tiene isola spenta o perché chi ha la chiave pubblica un numero ancora più alto: isola gli crede, finché ha la chiave vecchia;
- **non c'è nessuna revoca a distanza**: isola non chiede a nessuno se una chiave vale ancora, e la firma di un rilascio vale per sempre.

Se il file è perso ma nessuno lo ha preso la chiave non è rubata: vedi sopra, si reinstalla a mano.

## Un rilascio

1. Sul ramo `v3-assistente` porta la versione nel `Cargo.toml` di `assistente` (e in `Cargo.lock`).
2. Nel `CHANGELOG.md` aggiungi la sezione `## [3.X.Y] - AAAA-MM-GG`. **Subito sotto il titolo** ci va un capoverso di testo semplice, al più 500 caratteri: è quello che isola mostra. Niente segni di Markdown né collegamenti lì; se ce ne sono, `rilascia` si ferma. Tutta la sezione diventa la pagina del rilascio, pubblica: scrivine una nuova e breve (al più 20.000 caratteri), per chi installa, e non rinominare `[Unreleased]`, che raccoglie note di lavoro.
3. Commit, push, e aspetta che `v3-build.yml` sia verde su quel commit.
4. Ricompila `isola-firma` da quel commit, e chiudi gli altri lavori nel repository.
5. `isola-firma rilascia 3.X.Y`. Controlla tutto, compila da zero in una cartella temporanea, chiede la frase, firma, verifica, crea il tag **solo in locale** e una **bozza** su GitHub.
   Prima della frase mostra versione, commit e note che sta per firmare: leggile.
6. Guarda la bozza su GitHub. **Non pubblicarla dal sito** («Publish release»): salterebbe la verifica, creerebbe un tag non annotato e potrebbe diventare «Latest» al posto della v2.1.2. Prova lo zip su un PC, se puoi.
   **Conserva sempre le impronte stampate da `rilascia`, fuori da GitHub** e non sullo stesso PC: se un giorno la chiave viene rubata, sono l'unico modo di riconoscere i tuoi rilasci. Al primo rilascio guarda che `pubblica` le mostri tutte e sei: se dice che GitHub non ne dice l'impronta, aggiorna `gh`.
7. `isola-firma pubblica 3.X.Y`. Mostra le impronte dei file su GitHub, chiede di scrivere la versione, riscarica la bozza, la verifica, spinge il tag e pubblica. «Latest» resta la v2.1.2, che serve a chi usa ItsyHome v2; si sposta solo con `--rendi-latest`.
8. Guarda che `verifica-rilascio.yml` sia verde. Se è rosso, o se non è partito, lancia `isola-firma verifica v3.X.Y` e, se non torna, ritira il rilascio.

### Se qualcosa si ferma a metà

- `rilascia` toglie da solo il tag locale, il worktree e i file temporanei. Una bozza a metà su GitHub no: si cancella dalla pagina dei rilasci.
- **Con Ctrl+C o a finestra chiusa non toglie niente.** Possono restare una cartella `isola-firma-…` in `%TEMP%` (il giro dopo la nomina), un worktree (`git worktree list`, poi `git worktree remove <cartella>`), e il tag locale (`git tag -d v3.X.Y`, solo se su GitHub non c'è la sua bozza).
- Un programma che non risponde viene fermato: `tar` dopo 10 minuti, `git` 15, `gh` 60, `cargo` 4 ore. I programmi che ha avviato lui possono restare aperti.
- `pubblica` si può ripetere. Se il tag è già su GitHub e la bozza no, il tag non si spinge di nuovo.

### Che cosa resta scoperto

- Fra l'ultima lettura della bozza e la pubblicazione passano uno o due secondi, e chi avesse accesso al repository su GitHub potrebbe cambiare un file anche dopo. Isola verifica sempre la firma e rifiuterebbe quei file (non se sono firmati con una chiave rubata che riconosce ancora); **chi installa a mano dallo zip no**. Per questo la verifica si può ripetere in ogni momento.
- La verifica su GitHub usa il codice del tag: trova gli errori, non difende da chi controllasse il repository. Da quello difende la chiave, che su GitHub non c'è.
- **Chi controlla il repository può nascondere i rilasci nuovi**: se li toglie, isola non ha modo di saperlo e dice di essere aggiornata. Con rilasci falsi sopra a quelli buoni li nasconde solo se ne mette almeno tre, e in quel caso isola dice che la più alta non è valida.
- **Una versione firmata e poi ritirata resta firmata.** Chi controlla il repository può ripubblicarla: la installerebbe solo chi ha una versione ancora più vecchia, perché isola non scende mai da sola. Non c'è un elenco di versioni revocate; il rimedio è pubblicarne una più alta.
- Il compilatore Rust, il linker e le librerie di Visual Studio e di Windows sono quelli del PC che compila: nel repository non è scritto quali, e nessuno li confronta. Tieni aggiornato quel PC, e installali solo dalle pagine ufficiali.

### Le dipendenze, Skia, e i percorsi di questo PC

- **Le dipendenze si riscaricano a ogni rilascio** da crates.io, in una cartella di cargo temporanea e vuota: quella di tutti i giorni (`%USERPROFILE%\.cargo\registry`) la può aver cambiata un altro programma, e non si usa. Serve la rete, e almeno 6 GB liberi sul disco di `%TEMP%` (una prova ne ha usati 3, con un minuto e mezzo per scaricare e tredici per compilare). Il compilatore resta quello installato. Non difende da un programma ostile che gira **mentre** si compila o si firma.
- **Skia si scarica già compilata.** Il pacchetto `skia-bindings` la prende da `github.com/rust-skia/skia-binaries` mentre si compila, senza controllarla. Lo fa `rilascia`, prima della frase: deve esserci un solo archivio, col nome e l'impronta scritti in `crates/firma-rilascio/src/esterni.rs`, e il registro del pacchetto deve dire che si è spacchettato al primo colpo, senza un secondo scaricamento e senza compilare Skia dai sorgenti. Se no ci si ferma. L'impronta prova che è lo stesso archivio di quando l'abbiamo scritta, non che dentro sia buono.
- **Quando `skia-bindings` cambia nel `Cargo.lock`** la prova `impronta_della_versione_nel_lock` cade. Per rinnovare: compila; prendi il nome dell'archivio in `<cartella di compilazione>\…\build\skia-bindings\…\out\.cache`; leggi l'impronta (`sha256:…`) accanto a quel file nella pagina del rilascio con lo stesso numero su GitHub; controlla che sia quella del file (`Get-FileHash`); scrivi nome, dimensione, impronta e `SKIA_BINDINGS` in `esterni.rs`. Se le due impronte sono diverse, fermati. Anche cambiare le funzioni di Skia cambia il nome dell'archivio. Guarda anche che il pacchetto nuovo scriva ancora le stesse parole (`registro_buono` in `esterni.rs`; il registro è in `…\build\skia-bindings\…\run\stdout`).
- **`curl`**: con un `.curlrc` o un `_curlrc` (nella cartella dell'utente, in `%APPDATA%`, accanto a `curl.exe`) `rilascia` si ferma. Spostalo e ripeti.
- **I percorsi** della cartella dell'utente, di cargo, di rustup e della compilazione si sostituiscono con `--remap-path-prefix`. Prima della frase `rilascia` li cerca nei tre eseguibili, e cerca anche quello del repository: se ne trova uno si ferma e dice quale, senza scriverlo.

## La versione minima

Ogni rilascio dice da quale versione ci si può arrivare: è `MINIMA` in `crates/firma-rilascio/src/rilascia.rs`, oggi la 3.0.0. Se un giorno serve un passaggio intermedio la si alza, e chi è più indietro installa prima il passaggio e poi la nuova. **La `MINIMA` deve essere una versione che resta pubblicata**: se il passaggio non si trova, isola dice di scaricare la nuova da GitHub, a mano. Isola salta le versioni fra la `MINIMA` e la più alta: ci va quindi l'**ultima** versione buona da cui si può passare (la 3.1.1 corretta, non la 3.1.0). Se poi quella si corregge o si ritira, pubblica anche una versione più alta con la `MINIMA` nuova.

## Ritirare un rilascio

Riportarlo in bozza o cancellarlo da GitHub **non basta**:

- ferma solo le isole **aperte**, e solo al loro prossimo controllo (fino a 4 ore dopo);
- chi l'ha già scaricato e pronto, e sceglie «Esci» prima di quel controllo, **lo installa all'avvio dopo**. Se invece spegne il PC senza «Esci» non si installa da solo: isola lo ripropone, finché un controllo non vede che è stato ritirato;
- a chi l'ha già installato non cambia niente.

**Il rimedio vero è pubblicare una versione più alta**, corretta: ritira, correggi, e rilascia subito la successiva. Il numero di un rilascio ritirato non si riusa mai.
