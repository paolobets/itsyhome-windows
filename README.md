# ItsyHome for Windows

[![Version](https://img.shields.io/badge/version-2.1.2-blue.svg)](https://github.com/paolobets/itsyhome-windows/releases)
[![License: MIT](https://img.shields.io/badge/License-MIT-yellow.svg)](https://opensource.org/licenses/MIT)

Client per **Home Assistant** nella system tray di Windows.
Controlla luci, termostati, cover, scene e molto altro direttamente dalla barra delle applicazioni, senza aprire il browser.

**Novità in v2.1**: Notifiche push da Home Assistant tramite registrazione mobile app, WebSocket persistente, e webhook locale configurable.
**Novità in v2.0**: Migrato da Electron a Tauri 2.0 — installer 22x più leggero, RAM ridotto dell'80%, startup 4x più veloce.

---

## Due programmi: ItsyHome v2 e isola (v3)

| | ItsyHome v2 | isola (v3) |
|---|---|---|
| Che cos'è | il menu di Home Assistant nella tray | un assistente in alto al centro dello schermo: Home Assistant, PC, Claude Code |
| A che punto è | **v2.1.2, da installare** ([Installazione](#installazione)) | in sviluppo: **nessun rilascio ancora** |
| Dove sta | `src-tauri/`, `src/` | `crates/`, ramo `v3-assistente` |

La v2.1.2 è quella che GitHub indica come «Latest», e lo resta anche quando usciranno i primi rilasci di isola: i loro tag cominciano per `v3.` e si scelgono dall'elenco dei [rilasci](https://github.com/paolobets/itsyhome-windows/releases). Sono due programmi separati: isola non aggiorna e non toglie la v2.

### Installare isola, quando ci sarà un rilascio

1. Dal rilascio `v3.X.Y` scarica `isola-3.X.Y-windows-x64.zip` (Windows 10 versione 1709 o successiva, o Windows 11, a 64 bit).
2. Scompatta tutto in `%LOCALAPPDATA%\Programs\isola\` e avvia `assistente.exe`. Non servono diritti di amministratore.
3. SmartScreen può avvisare, perché i programmi non hanno un certificato a pagamento: «Ulteriori informazioni» › «Esegui comunque». Il `LEGGIMI.txt` nello zip lo spiega, e dice come togliere isola.

Gli aggiornamenti dopo il primo li potrà scaricare isola da sola, solo se firmati con la chiave del progetto. Oggi quella chiave non esiste ancora e l'aggiornamento è spento.

### Verificare un rilascio di isola

Ogni rilascio v3 avrà un elenco dei file con le loro impronte (`isola-manifest.json`) e la sua firma (`isola-manifest.json.sig`). Dopo la pubblicazione li ricontrolla GitHub (`verifica-rilascio.yml`). Per farlo da te, su Windows, con [Rust](https://rustup.rs) e una copia di questo repository al tag del rilascio (`git checkout v3.X.Y`):

```powershell
cargo run --release --locked -p firma-rilascio -- verifica v3.X.Y
```

Scarica i file, controlla firma, impronte e contenuto dello zip, e poi li cancella. Al posto del tag accetta una cartella coi sei file già scaricati. Finché non c'è una chiave pubblica in `chiavi.rs` risponde che non può verificare. Come si prepara un rilascio: [docs/RILASCIO.md](docs/RILASCIO.md).

### Che cosa c'è nella v3

Un assistente «isola» sempre presente in alto al centro dello schermo, al posto del menu nella tray. Si costruisce dal ramo `v3-assistente`.

- **Pillola** di 124 × 32 con due occhi che cambiano umore; si allarga quando qualcosa chiede attenzione e si può ritirare in una linea sottile.
- **Pannello** 800 × 340, un'isola nera al bordo alto con la barra in basso (ricerca, schede, volume): la **Panoramica** è una griglia di carte (di serie) o un orologio con la fascia e le tessere, a scelta in Impostazioni › Isola › Panoramica; poi le pagine **Agenti** (le sessioni di Claude Code), Casa, PC e Collegamenti, e la **Coda** delle cose in attesa. Impostazioni in una finestra dedicata.
- **Menu ed «Esci»**: il menu dell'isola (Impostazioni, Informazioni, Giro di benvenuto, Ritira l'isola, Esci) sta nel «⋯» in alto a destra del pannello; il clic destro sulla pillola non fa nulla. L'icona nella barra è facoltativa e spenta di serie (Impostazioni › Sistema). Fuori da Windows, dove menu e icona non ci sono, «Esci» sta in Impostazioni › Sistema.
- **Giro di benvenuto** al primo avvio di un'installazione nuova: cinque passi nel pannello, che si possono saltare. Si rifà dal «⋯» o da Impostazioni › Informazioni.
- **Finestra di gestione** in un processo separato (`itsyhome-gestione`), con riquadro web senza JavaScript e senza risorse remote.
- Home Assistant solo via eventi WebSocket (nessun polling); token nell'archivio sicuro del sistema (Gestione credenziali su Windows), mai nel file di configurazione.
- Rust + [Slint](https://slint.dev) (renderer Skia software) e wry; workspace in `crates/` (i programmi `assistente`, `gestione` e `claude-hook`, e le loro librerie). La v2 in `src-tauri/` resta fuori dal workspace.

```powershell
cargo test --workspace
cargo build --release -p assistente -p gestione
# Prove senza la casa vera: prima si costruisce il Home Assistant finto (un esempio di casa-core)...
cargo build --release -p casa-core --examples
# ...poi la cartella di prova, il finto HA in ascolto e l'assistente che lo usa
.\target\release\examples\finto_ha.exe prepara "$env:TEMP\itsyhome-prova" 18161
Start-Process .\target\release\examples\finto_ha.exe -ArgumentList '18161'
$env:ITSYHOME_ASSISTENTE_DIR = "$env:TEMP\itsyhome-prova"; .\target\release\assistente.exe
```

Scorciatoie: **Ctrl+Alt+Maiusc+Spazio** apre il pannello, **Ctrl+Alt+Maiusc+I** ritira o rimette la pillola. Misure di memoria e CPU nel [CHANGELOG](CHANGELOG.md).

### Claude Code e API Claude

L'isola può dirti che cosa fanno le tue sessioni di Claude Code (lavora, ti aspetta, ha finito), farti rispondere ai permessi dalla pillola e mostrarti i limiti dell'abbonamento e la spesa delle API. Tutto è facoltativo e spento finché non lo colleghi. Il collegamento con le sessioni è **solo per Windows**; la lettura di spesa e consumi via API funziona anche altrove (vedi sotto).

**Collegare Claude Code**
1. Apri Impostazioni › Agenti e scegli «Collega Claude Code».
2. Prima di cambiare qualcosa l'isola ti mostra un'**anteprima** di ciò che scriverà nel file delle impostazioni di Claude Code (`settings.json`): leggila e conferma.
3. Se confermi, l'isola salva una copia del file com'era (`settings.json.isola-bak`) e aggiunge solo le sue voci, lasciando intatte le tue. Nessuna variabile da impostare: le sessioni di Claude Code avviate dopo il collegamento usano le nuove voci.
4. «Scollega» **toglie le voci dell'isola e lascia il resto com'era** (la copia `.isola-bak` resta lì, se vuoi confrontare).

**Che cosa garantisce il canale protetto.** Claude Code e l'isola si parlano tramite un piccolo programma accanto all'isola (`isola-hook.exe`) e un canale interno di Windows riservato al tuo utente: nessuna porta di rete aperta, nessun codice o password da custodire, nessuna pagina web che possa raggiungerlo. Il programma controlla che dall'altra parte ci sia davvero l'isola, e l'isola controlla che arrivi davvero il programma; se qualcosa non torna, non viene inviato nulla. Il programma può rispondere a Claude Code in un solo caso: una tua decisione su un permesso, presa dalla pillola. Non può dare altri ordini né aggiungere istruzioni.

**Se l'isola è chiusa**, Claude Code continua a lavorare come sempre: i permessi si decidono nel terminale, come se l'isola non ci fosse. Se il canale è occupato da un altro programma l'isola lo dice con un avviso e non si collega.

**La pagina Agenti** (la scheda col terminale, subito dopo la Panoramica; prima si chiamava «Claude») ha un **elenco a sinistra e il dettaglio a destra**. In cima la sintesi: quante sessioni ti aspettano o lavorano, i due limiti dell'abbonamento come barre («5 ore» e «7 giorni»; dalla soglia che scegli diventano caldi) e la spesa del mese, con «Dettagli» se hai la chiave da amministratore. Dopo un riavvio, finché non arriva un dato nuovo, i limiti mostrano l'ultimo valore visto, attenuato, con «dalle 20:29» (anche nella carta di Agenti). L'**elenco** ha tutte le sessioni nell'ordine di urgenza, col nome della scheda di Claude Code (senza titolo, la cartella), che cosa fanno e da quanto; scorre se sono tante. Un clic su una riga (o ↑ e ↓) la sceglie e il dettaglio mostra cartella, strumento, da quanto e contesto; **«Apri il terminale»**, o Invio sulla riga, porta davanti il terminale di quella sessione. Se un dato manca, l'isola scrive «—» o «nessun dato», mai uno zero inventato.

**Un permesso si decide anche qui.** Se una sessione chiede un permesso, il suo dettaglio è il permesso: il comando intero (o il file, l'indirizzo, la ricerca), la sessione e la cartella, e in basso a destra «Nega» e «Consenti», uguali e senza «Sempre». Come dalla Coda: l'anello è su «Nega», «Consenti» si accende solo dopo che hai letto il testo fino in fondo e concede solo con Ctrl+Invio o il clic, e per 600 ms dopo la comparsa i due pulsanti sono spenti. Anche il clic sulla pillola con un permesso porta qui, con la sessione già scelta.

**La chiave da amministratore (facoltativa).** Per la spesa e i consumi serve una chiave da amministratore dell'organizzazione Anthropic. L'isola la usa **solo per leggere** (un elenco chiuso di sette letture, nessuna modifica possibile). Creala nella Console (Impostazioni › Admin keys) **con una scadenza**, incollala in Impostazioni › Agenti › «Chiave da amministratore» e usa «Prova». Resta nell'archivio sicuro di Windows (Gestione credenziali), mai in un file; dopo il salvataggio se ne vedono solo le ultime 4 cifre. «Togli» la cancella. I dati arrivano con 4–24 ore di ritardo e si rileggono ogni 3 ore.

**«Dettagli delle API»**: dalla card della spesa si apre una finestra con cinque schede di sola lettura (Spesa, Token, Chiavi, Workspace e membri, Limiti), con «Apri la Console» per andare alla pagina giusta del sito.

**Soglie.** I quadranti della Panoramica non ci sono più (la carta di Agenti riassume le sessioni; i limiti e la spesa stanno nella pagina Agenti). In Impostazioni › Agenti › Avvisi scegli la soglia dei limiti (da 50 a 100 %, di serie 80 %) e, se vuoi, una soglia di spesa mensile in dollari: l'isola avvisa una volta per finestra o per gradino, e segnala una spesa insolita (ieri più di tre volte la media). Lasciando vuota la soglia di spesa non ci sono avvisi di spesa.

**Solo su Windows:** il canale protetto e il collegamento con Claude Code (hook, barra di stato, permessi dalla pillola) e il «porta davanti» del terminale di una sessione. Su macOS e Linux la sezione di collegamento dice «Disponibile solo su Windows»; la chiave da amministratore, i dettagli delle API e le soglie funzionano ovunque.

---

## Funzionalità

### System Tray
- **Icona nella tray** con stati visivi distinti: connesso, in connessione, disconnesso, errore
- **Badge notifiche** (rosso): conta le notifiche persistenti attive in Home Assistant
- **Badge aggiornamenti** (blu): conta le entità `update.*` disponibili
- **Clic sinistro** → apre/chiude il menu popup
- **Clic destro** → menu contestuale con Impostazioni, Apri HA, Esci

### Menu Popup
- **Barra superiore** con nome dell'ambiente attivo, badge notifiche/aggiornamenti e pulsante 🌐 per aprire HA nel browser
- **Preferiti** in cima: dispositivi contrassegnati come preferiti, ad accesso rapido
- **Room/aree** in ordine personalizzabile con collapse/espandi
- **Controllo per tipo di entità:**
  - 💡 **Luci** — toggle on/off + slider luminosità inline + bottone colore (anello arcobaleno RGB / sfumatura temperatura bianco); clic sul bottone apre un **picker 2D a canvas** drag-and-drop (asse X = tonalità, asse Y = saturazione/luminosità)
  - 🔌 **Switch** — toggle on/off
  - 🌡️ **Clima** (termostati) — temperatura target +/- e modalità operative
  - 🪟 **Cover** (tapparelle, garage, porte) — pulsanti Apri / Stop / Chiudi
  - 🔒 **Lock** (serrature) — blocca / sblocca
  - 💨 **Fan** — toggle on/off
  - 💧 **Humidifier** (umidificatori) — toggle on/off
  - 🚰 **Valve** (valvole) — toggle on/off
  - 📊 **Sensor** (sensori) — valore + unità di misura in sola lettura
  - 🔐 **Alarm** (antifurto) — disarma / arma casa / arma assente / arma notte
  - 📷 **Camere** — anteprima MJPEG integrata nel popup (attivabile/disattivabile)
  - ✨ **Scene** — attivazione con un clic
- **Aggiornamento in tempo reale** via WebSocket (nessun polling)

### Notifiche push
- **Tre canali di notifica** disponibili contemporaneamente:
  - **Canale WebSocket** (sempre attivo): sottoscrizione a `persistent_notification_created` di Home Assistant. Funziona subito con qualunque automazione HA che usa `persistent_notification.create`.
  - **Registrazione mobile app**: creazione di `notify.mobile_app_itsyhome_<hostname>` in HA automazioni (come l'app companion ufficiale). Un clic su "Registra con Home Assistant" nella sezione Notifiche.
  - **Webhook locale** (Axum, porta default 7421): Home Assistant invia notifiche direttamente all'app quando `notify.mobile_app_*` è chiamato in un'automazione. Richiede una regola nel firewall di Windows per la porta configurata.

### Multi-Ambiente
- Gestione di **più server Home Assistant** con credenziali separate
- Connessione / disconnessione per ambiente con indicatore di stato
- Test di connessione prima del salvataggio

### Impostazioni
- **Tab HA** — elenco server, aggiunta, modifica, rimozione, test connessione
- **Tab Accessori** — lista completa di tutti i dispositivi organizzata per area:
  - Gruppo **Preferiti** sempre in cima, riordinabile via drag-and-drop
  - Icona area personalizzabile (picker emoji)
  - Riordinamento aree via drag-and-drop
  - Riordinamento dispositivi all'interno dell'area via drag-and-drop
  - Pulsante 👁 per mostrare/nascondere singoli dispositivi dal menu
  - Nomi grigi per i dispositivi nascosti
  - Icone entità allineate al popup (cover e sensori usano `deviceClass`)
- **Tab Camere** — toggle per abilitare/disabilitare la sezione camere nel popup
- **Tab Generali** — toggle avvio automatico con Windows

### Persistenza
- Tutte le preferenze salvate localmente con `tauri-plugin-store`
- Ordine aree, ordine dispositivi, preferiti, nascosti, icone area
- Token e URL HA salvati in modo sicuro nel profilo utente

---

## Requisiti

- Windows 10/11 x64
- Home Assistant 2022+ con Long-Lived Access Token

---

## Installazione

Questa sezione e le seguenti riguardano ItsyHome v2; per isola vedi [sopra](#installare-isola-quando-ci-sarà-un-rilascio).

Scarica `ItsyHome-Setup-x.x.x.exe` dalla sezione **Releases** ed eseguilo.
L'installer NSIS permette di scegliere la cartella di installazione e crea un collegamento nel menu Start.

---

## Configurazione notifiche

### Setup rapido (canale WebSocket - nessuna configurazione richiesta)
Le notifiche via WebSocket funzionano subito: qualunque automazione HA che chiama `persistent_notification.create` arriverà all'app.

Esempio di automazione HA:
```yaml
alias: Test notifica
trigger:
  platform: time_pattern
  minutes: "/10"
action:
  - service: persistent_notification.create
    data:
      title: "Test ItsyHome"
      message: "Notifica di prova"
```

### Setup avanzato (registrazione mobile app + webhook)
Per creare un servizio `notify.mobile_app_*` personalizzato:

1. **Installa ItsyHome** ed eseguilo.
2. Apri **Impostazioni → Notifiche**.
3. Configura la porta webhook (default **7421**) se necessario.
4. Clicca **"Registra con Home Assistant"**.
5. Dopo il successo, vedrai il nome del servizio: es. `notify.mobile_app_mypc`.
6. Apri il firewall di Windows per la porta configurata (7421 di default).
   - Opzionalmente usa `netsh advfirewall firewall` per aggiungere la regola in automatico (vedi documentazione Tauri).
7. Usa il servizio nelle tue automazioni HA:

```yaml
alias: Allarme rilevato
trigger:
  platform: state
  entity_id: binary_sensor.entrance_motion
  to: 'on'
action:
  - service: notify.mobile_app_mypc
    data:
      title: "Allarme"
      message: "Movimento rilevato all'ingresso"
```

**Nota**: La porta del webhook deve essere raggiungibile dal server Home Assistant (solitamente nella stessa rete locale). Se HA è in cloud o in rete diversa, la connessione non avrà successo.

---

## Sviluppo

```bash
npm install
npm run dev        # modalità sviluppo con hot-reload (Vite dev server + tauri dev)
npm run build:vite # compila frontend in dist/
npm run build:release # compila frontend + backend + crea installer (build-release.bat)
```

Per la build di produzione, è importante mantenere l'ordine:
1. `npm run build:vite` — compila il frontend TypeScript/Vite in `dist/`
2. `cargo build --release` — compila il backend Rust (embeds `dist/` nel binario)
3. `npx tauri bundle` — crea MSI + NSIS installer

È possibile usare lo script `build-release.bat` che automatizza l'intero processo.

### Stack tecnico
- **Tauri 2.0** — framework desktop con Rust backend + WebView2 frontend
- **Rust** (tokio, tokio-tungstenite, reqwest) — backend completo con WebSocket e HTTP
- **TypeScript + Vite 6** — frontend compilato in HTML/CSS/JS
- **tauri-plugin-store** — persistenza configurazione
- **tauri-plugin-autostart** — avvio automatico con Windows
- **tauri-plugin-single-instance** — singola istanza applicazione

---

## Struttura del progetto

```
src-tauri/
├── src/
│   ├── lib.rs          # Setup Tauri: tray, finestre, plugin
│   ├── commands.rs     # Comandi Tauri (window_resize, show_popup, ecc.)
│   ├── refresh.rs      # Ciclo aggiornamento dati HA
│   ├── types.rs        # Tipi condivisi Rust (AppEntity, MenuData, ecc.)
│   └── ha/
│       ├── client.rs   # Client WebSocket Home Assistant
│       ├── mapper.rs   # Mappa stati HA → AppEntity
│       └── models.rs   # Modelli raw HA API
├── Cargo.toml
└── tauri.conf.json
src/
├── lib/api.ts          # Adapter IPC unico (invoke/listen Tauri)
├── shared/
│   ├── types.ts        # Tipi TypeScript condivisi
│   └── roomIcons.ts    # Icone emoji aree
└── renderer/
    ├── popup/          # UI menu popup (main.ts, entities.ts, style.css)
    └── settings/       # UI impostazioni (main.ts, style.css)
build-release.bat       # Script build produzione (Windows)
```

---

## Performance

Miglioramenti significativi rispetto a Electron v1.x:

| Metrica | v1.x (Electron) | v2.0 (Tauri) | Miglioramento |
|---|---|---|---|
| Dimensione installer | ~180 MB | ~8 MB | 22x più piccolo |
| RAM (idle) | ~120 MB | ~25 MB | 5x meno memoria |
| Cold startup | ~2 s | < 500 ms | 4x più veloce |

---

## Versioning

| Versione | Note |
|----------|------|
| 2.1.2    | Fix: webhook server push notifiche non arrestabile su re-registrazione o unregister; unregister ora ferma correttamente il server HTTP |
| 2.1.1    | Fix: mobile app registration schema validation — HA richiede `push_token` e `push_url` insieme nel gruppo `app_data` |
| 2.1.0    | Notifiche push da Home Assistant: canale WebSocket persistente, registrazione mobile app con `notify.mobile_app_*`, webhook locale (Axum) configurabile |
| 2.0.1    | Fix: custom-protocol Cargo feature per embedded frontend, versioning manifests, build script PATH |
| 2.0.0    | Migrazione da Electron a Tauri 2.0 — 22x installer più piccolo, 5x meno RAM, 4x startup più veloce |
| 1.0.3    | Bug fix & ottimizzazioni: reject pending WebSocket su disconnect, race condition animationend, interval leak telecamere, pointercancel hue picker, O(n²)→O(n) ordinamento aree/dispositivi, singolo loop stati HA, resize RAF debounce, WeakMap draw fn |
| 1.0.2    | Redesign UX popup: animazioni fade + slide pannello dettaglio, picker colore 2D canvas per luci RGB, slider luminosità inline, bottone colore ring-style, badge con icone 🔔/⬆ |
| 1.0.1    | Menu popup spostabile (drag dalla top bar), bottone _ per nascondere nella tray invece di chiudere |
| 1.0.0    | Prima release pubblica — multi-env, badge notifiche/aggiornamenti, preferiti, eye-toggle, icone cover/sensor |

---

## Licenza

MIT
