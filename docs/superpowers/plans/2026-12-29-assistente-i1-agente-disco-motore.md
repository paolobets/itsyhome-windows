# I1 Agente disco — motore in sola lettura: piano

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** un processo separato che legge le cartelle indicate e riferisce doppioni e versioni, senza poter modificare nessun file dell'utente.

**Architecture:** `disco-protocollo` definisce i messaggi JSON; `disco` contiene perimetro, scansione, impronte, doppioni, versioni, indice e ciclo del motore; `assistente.exe --motore-disco` lo avvia prima di istanza unica e interfaccia. Nessun modulo, pagina o avviso in questa fetta: arrivano con I2.

**Tech Stack:** Rust 2021; `serde`, `serde_json`, `ring` 0.17 (SHA-256), `windows-sys` 0.52, `tempfile` nei test. Tutti già nel `Cargo.lock`: nessun crate esterno nuovo.

**Spec:** `docs/superpowers/specs/2026-12-26-assistente-agente-disco-design.md` §3, §5, §6, §12, §14, §15, §16 (I1); regole comuni in `2026-12-16-assistente-punti-restanti-design.md` §1.

## Quando si esegue
Piano approvato da Paolo il 29/12/2026. Esecuzione: superpowers:subagent-driven-development, con revisori separati.

Dopo la chiusura del resto di F6 e **prima di H5** (Paolo, 29/12). Nel repo principale, sul ramo `v3-assistente`: un worktree avrebbe una sua `target` da decine di GB. File condivisi con altre fette: solo `Cargo.toml`, `Cargo.lock`, `crates/assistente/Cargo.toml`, `main.rs`, `CHANGELOG.md`, `test-finale-isola.md`.

## Global Constraints
- **Sola lettura**: nel crate `disco` l'unica scrittura è l'indice, nella cartella dati ricevuta all'avvio.
- Nessun eseguibile nuovo: `assistente.exe --motore-disco`, senza finestre, tubo né icona.
- Una riga JSON per messaggio; stdin chiuso → il processo esce. Nessuna rete, nessun token, nessun segreto.
- «Identici» solo dopo SHA-256 completo. RAM durante un giro ≤ 150 MB; letture a blocchi.
- Mai: le cartelle escluse dalla richiesta, Windows, Program Files, ProgramData, AppData, repository git, collegamenti e giunzioni, file solo-cloud, file modificati nelle ultime 24 ore, file aperti da altri in scrittura.
- Codice Windows sotto `cfg(windows)` con stub: `cargo test --workspace` e `cargo clippy --workspace --all-targets -- -D warnings` passano sui 3 sistemi.
- `Debug` scritto a mano per ogni tipo che porta nomi o percorsi: solo contatori. Errori senza percorsi.
- API di Windows: pagina ufficiale letta e citata in testa al modulo con la data, prima del codice.
- Test solo in cartelle temporanee, mai su file veri né su dischi di rete. Commit locali; push solo col suo ok.

## Review Focus
1. **Cartella OneDrive**: ha un punto di analisi (reparse) come una giunzione ma va percorsa; i suoi file solo-cloud non vanno mai aperti, altrimenti si scaricano. → Task 2, Task 3
2. **Unità di rete mappata** (`N:`): sembra un disco locale ma è in rete; in I1 va rifiutata. → Task 2
3. **File che cambia o sparisce durante la lettura**: escluso dal risultato, il giro continua. → Task 4
4. **Cartella negata o nome non Unicode**: contata e saltata, mai un arresto. → Task 3
5. **Fotocamera e scansioni** (`IMG_0001`, `IMG_0002`): non sono versioni dello stesso file. → Task 5

## Decisioni del piano
- **D1 · Reparse:** si percorre solo il tag cloud, `tag & 0xFFFF0FFF == 0x9000001A`; ogni altro tag (giunzione `0xA0000003`, link `0xA000000C`, sconosciuti) si salta. Esempio visto dal vero: una cartella OneDrive col tag `0x9000701A`.
- **D2 · Solo cloud:** attributi `OFFLINE 0x1000`, `RECALL_ON_OPEN 0x40000`, `RECALL_ON_DATA_ACCESS 0x400000`: ne basta uno.
- **D3 · Radici ammesse in I1:** percorsi assoluti su unità `DRIVE_FIXED`. UNC, `\\?\`, `\\.\` e unità di rete rifiutati. Un archivio di rete, se configurato, entra con I3.
- **D4 · Memoria:** primo passaggio, solo il conteggio per dimensione; secondo passaggio, percorsi dei soli file con dimensione ripetuta. Le versioni si cercano una cartella alla volta.
- **D5 · Soglia dei doppioni:** 100 KB, regolabile. Sotto, il guadagno non vale la domanda.
- **D6 · Tetti dell'esito:** 500 gruppi, 100 file per gruppo, i più pesanti per primi; quanti restano fuori è un numero nell'esito.
- **D7 · Ripresa:** non si salva la posizione. L'indice conserva le impronte già calcolate e un giro ripetuto le riusa.
- **D8 · Rimandati:** installer, scaricati, grandi e fermi (I2); raccolte sovrapposte e doppioni nell'archivio di rete (I3).

## File
| File | Responsabilità |
|---|---|
| `crates/disco-protocollo/src/lib.rs` | messaggi, tetti, lettura e scrittura di una riga |
| `crates/disco/src/perimetro.rs` | radici ammesse, cartelle escluse |
| `crates/disco/src/sistema.rs` | attributi, tag, tipo di unità, identità del file, priorità bassa (Windows + stub) |
| `crates/disco/src/scorri.rs` | visita delle cartelle |
| `crates/disco/src/impronte.rs` | impronta parziale e completa |
| `crates/disco/src/indice.rs` | indice su disco |
| `crates/disco/src/doppioni.rs`, `versioni.rs` | i due controlli |
| `crates/disco/src/motore.rs` | ciclo stdin/stdout, pausa e arresto |
| `crates/assistente/src/main.rs` | ramo `--motore-disco` |

---

### Task 1: Protocollo

**Files:** Create `crates/disco-protocollo/{Cargo.toml,src/lib.rs}`; Modify `Cargo.toml` (members).

**Interfaces — Produces:**
```rust
#[serde(tag = "tipo", rename_all = "snake_case")]
pub enum Comando { Avvia(Richiesta), Pausa, Riprendi, Ferma }
pub struct Richiesta { pub radici: Vec<String>, pub escluse: Vec<String>, pub dati: String, pub minimo_byte: u64 }
#[serde(tag = "tipo", rename_all = "snake_case")]
pub enum Evento { Pronto { versione: u32 }, Avanzamento { file: u64, byte: u64 }, Esito(Esito), Errore { codice: Codice } }
pub enum Codice { RigaNonValida, RadiceRifiutata, DatiNonScrivibili, GiaInCorso }
pub struct Esito { pub completo: bool, pub doppioni: Vec<Gruppo>, pub versioni: Vec<Gruppo>, pub esclusi_dai_tetti: u64, pub contatori: Contatori }
pub struct Gruppo { pub file: Vec<VoceFile>, pub byte_recuperabili: u64 }
pub struct VoceFile { pub percorso: String, pub byte: u64, pub modificato: i64, pub onedrive: bool }
pub struct Contatori { pub file: u64, pub cartelle: u64, pub solo_cloud: u64, pub negati: u64, pub recenti: u64, pub cambiati: u64, pub nomi_illeggibili: u64 }
pub const VERSIONE: u32 = 1; pub const RIGA_MASSIMA: usize = 1 << 20; pub const GRUPPI_MASSIMI: usize = 500; pub const FILE_PER_GRUPPO: usize = 100; pub const MINIMO_BYTE: u64 = 100 * 1024;
pub fn comando_da_riga(s: &str) -> Result<Comando, Codice>;
pub fn riga_da_evento(e: &Evento) -> String;
```
`modificato` = secondi Unix. `RIGA_MASSIMA` vale per i comandi in arrivo.

- [ ] **Step 1: test che falliscono** — `andata_e_ritorno` (ogni variante uguale a sé stessa, riga senza `\n`); `riga_oltre_il_tetto` e `tipo_sconosciuto` → `Err(Codice::RigaNonValida)`; `campo_in_piu_tollerato`; `debug_senza_percorsi`:
```rust
let v = VoceFile { percorso: r"C:\x\segreto.pdf".into(), byte: 7, modificato: 0, onedrive: false };
assert!(!format!("{v:?}").contains("segreto"));
```
  Lo stesso controllo per `Richiesta`, `Gruppo`, `Esito`, `Comando`, `Evento`.
- [ ] **Step 2:** `cargo test -p disco-protocollo` → non compila.
- [ ] **Step 3:** implementa i tipi e le due funzioni.
- [ ] **Step 4:** `cargo test -p disco-protocollo` → passa.
- [ ] **Step 5:** commit `feat(disco): protocollo del motore (I1)`.

### Task 2: Perimetro e attributi

**Files:** Create `crates/disco/{Cargo.toml,src/lib.rs,src/sistema.rs,src/perimetro.rs}`; Modify `Cargo.toml`.

**Interfaces — Produces:**
```rust
// sistema.rs
pub enum Reparse { Nessuno, Cloud, Altro }
pub fn reparse_da_tag(tag: Option<u32>) -> Reparse;
pub fn solo_cloud(attributi: u32) -> bool;
pub fn unita_fissa(radice: &Path) -> bool;            // stub fuori da Windows: true
pub fn reparse_di(p: &Path) -> std::io::Result<Reparse>; // fuori da Windows: symlink → Altro
pub fn identita(f: &File) -> Option<(u64, u64)>;       // volume, numero del file
pub fn priorita_bassa();
// perimetro.rs
pub struct Perimetro { /* radici, escluse */ }
impl Perimetro {
    pub fn nuovo(r: &Richiesta, sistema: &[PathBuf], fissa: impl Fn(&Path) -> bool) -> Result<Self, Codice>;
    pub fn radici(&self) -> &[PathBuf];
    pub fn cartella_ammessa(&self, p: &Path) -> bool;
}
pub fn cartelle_di_sistema() -> Vec<PathBuf>;
```
`cartelle_di_sistema` legge le variabili `SystemRoot`, `ProgramFiles`, `ProgramFiles(x86)`, `ProgramData`, `APPDATA`, `LOCALAPPDATA`: solo cartelle di Windows e dei programmi. Le cartelle personali da saltare arrivano in `escluse`, dalla configurazione. Confronto per componenti, senza distinguere le maiuscole.

- [ ] **Step 1: leggi** su learn.microsoft.com le pagine «Reparse Point Tags», «File Attribute Constants», `GetDriveTypeW`, `GetFileInformationByHandle`, `SetPriorityClass` (`PROCESS_MODE_BACKGROUND_BEGIN`) e citale in testa a `sistema.rs`. Se smentiscono D1 o D2, fermati e riferisci.
- [ ] **Step 2: test che falliscono**
```rust
assert!(matches!(reparse_da_tag(Some(0x9000_701A)), Reparse::Cloud));
assert!(matches!(reparse_da_tag(Some(0xA000_0003)), Reparse::Altro));
assert!(matches!(reparse_da_tag(Some(0xA000_000C)), Reparse::Altro));
assert!(matches!(reparse_da_tag(None), Reparse::Nessuno));
assert!(solo_cloud(0x40_0020) && solo_cloud(0x4_0020) && solo_cloud(0x1020) && !solo_cloud(0x420));
```
  Per `nuovo` (test Windows): rifiutati con `RadiceRifiutata` `\\server\x`, `\\?\C:\x`, `\\.\C:`, `relativo\x`, `C:\a\..\Windows`, una radice dentro una cartella di sistema, `N:\` con `fissa` che risponde `false`, elenco vuoto. Per `cartella_ammessa`: `C:\WINDOWS\x` e una esclusa → `false`; `C:\Windows2` → `true`; una radice che **contiene** una cartella di sistema è ammessa, la cartella di sistema no.
- [ ] **Step 3:** `cargo test -p disco` → fallisce. **Step 4:** implementa. **Step 5:** ripeti → passa.
- [ ] **Step 6:** commit `feat(disco): perimetro e attributi dei file (I1)`.

### Task 3: Scansione

**Files:** Create `crates/disco/src/scorri.rs`.

**Interfaces — Consumes:** Task 2. **Produces:**
```rust
pub struct Trovato { pub percorso: PathBuf, pub byte: u64, pub modificato: SystemTime, pub onedrive: bool }
pub trait Controllo { fn prosegui(&self) -> bool; }     // attende in pausa; false = fermati
pub trait Attributi { fn attributi(&self, m: &Metadata) -> u32; fn reparse(&self, p: &Path) -> io::Result<Reparse>; }
pub struct AttributiVeri;
pub fn scorri(p: &Perimetro, a: &dyn Attributi, adesso: SystemTime, c: &dyn Controllo, n: &mut Contatori,
              cartella: &mut dyn FnMut(&Path, Vec<Trovato>)) -> bool;  // false = interrotta
```
Pila esplicita, nessuna ricorsione. La funzione riceve i file di una cartella per volta. Una cartella con `.git` (file o cartella) si salta con tutto ciò che contiene. `onedrive` = dentro una radice di `OneDrive`, `OneDriveConsumer` o `OneDriveCommercial` (variabili d'ambiente).

- [ ] **Step 1: test che falliscono** (cartelle temporanee, `Attributi` finto dove serve): `trova_i_file_annidati`; `salta_repo_git`; `salta_altri_reparse`; `percorre_cartella_cloud`; `solo_cloud_contato_e_non_restituito` (`solo_cloud == 1`); `recente_escluso` (23 h → fuori e `recenti == 1`, 25 h → dentro); `data_nel_futuro_e_recente`; `cartella_negata_non_ferma` (`reparse` finto dà errore → `negati == 1`, le sorelle restano); `ferma_a_meta` → `false`; `radici_una_dentro_l_altra`: ogni file una volta sola. Solo Unix: `nome_non_unicode` → `nomi_illeggibili == 1`. Solo Windows: `giunzione_vera_non_seguita`, creata con `mklink /J`.
- [ ] **Step 2:** `cargo test -p disco scorri` → fallisce. **Step 3:** implementa. **Step 4:** ripeti → passa.
- [ ] **Step 5:** commit `feat(disco): scansione in sola lettura (I1)`.

### Task 4: Impronte, indice e doppioni

**Files:** Create `crates/disco/src/{impronte.rs,indice.rs,doppioni.rs}`.

**Interfaces — Consumes:** `Trovato`, `Controllo`, `identita`. **Produces:**
```rust
pub type Impronta = [u8; 32];
pub enum Lettura { Fatta(Impronta), Cambiato, Interrotta, Negata }
pub fn parziale(t: &Trovato) -> Lettura;                       // SHA-256 di primi 64 KB + ultimi 64 KB
pub fn completa(t: &Trovato, c: &dyn Controllo) -> Lettura;    // blocchi da 1 MB
pub struct Indice;
impl Indice {
    pub fn apri(dati: &Path) -> Result<Self, Codice>;
    pub fn cerca(&self, t: &Trovato) -> Option<Impronta>;
    pub fn aggiungi(&mut self, t: &Trovato, i: Impronta) -> io::Result<()>;
    pub fn chiudi(self) -> io::Result<()>;
}
pub fn gruppi(candidati: Vec<Trovato>, i: &mut Indice, c: &dyn Controllo, n: &mut Contatori) -> (Vec<Gruppo>, bool); // false = interrotta
```
- Lettura: su Windows `share_mode(FILE_SHARE_READ | FILE_SHARE_DELETE)`: un file aperto in scrittura da altri dà `Negata`. Prima si ricontrollano gli attributi: se è diventato solo-cloud, `Cambiato`. Dimensione e data riviste dopo la lettura: diverse → `Cambiato`.
- Indice: `<dati>/disco-indice.jsonl`, una riga `{percorso, byte, modificato, impronta}` con `modificato` in nanosecondi; si aggiunge in coda e `chiudi` riscrive (temporaneo + rinomina) senza le voci superate. Contiene **solo impronte complete**. Riga illeggibile ignorata.
- `byte_recuperabili` = byte × (copie − 1). Due percorsi con la stessa `identita` valgono come un file solo.

- [ ] **Step 1: test che falliscono**: `uguali_raggruppati` (3 copie da 200 KB → un gruppo, recuperabili 400 KB); `stessa_dimensione_contenuto_diverso` e `diversi_solo_al_centro` → nessun gruppo (il secondo è il caso che la parziale non vede); `collegamento_fisico_non_e_doppione`; `cambiato_durante` (il `Controllo` finto riscrive il file fra due blocchi → fuori dal gruppo, `cambiati == 1`); `sparito` → il resto si raggruppa; `indice_riusato` (dopo `apri` nuovo, `cerca` risponde; con data cambiata `None`); `indice_rovinato_si_ricostruisce`; `interrotto_conserva_le_impronte`; `ordine_e_tetti` (501 gruppi → 500, i più pesanti).
- [ ] **Step 2:** `cargo test -p disco` → fallisce. **Step 3:** implementa. **Step 4:** ripeti → passa.
- [ ] **Step 5:** commit `feat(disco): impronte, indice e doppioni (I1)`.

### Task 5: Versioni dello stesso file

**Files:** Create `crates/disco/src/versioni.rs`.

**Interfaces — Produces:**
```rust
pub fn radice_del_nome(nome_senza_estensione: &str) -> (String, bool); // nome ripulito, true se è stato tolto un segno
pub fn versioni(file: &[Trovato], impronte: &dyn Fn(&Trovato) -> Option<Impronta>) -> Vec<Gruppo>;
```
Regola: minuscole; si tolgono **dalla fine**, ripetendo, i segni di versione preceduti da spazio, `-`, `_`, `.` o parentesi: `(n)`, `v`+cifre anche con punti, `rev`+cifre, `copia`, `copy`, `def`, `definitivo`, `finale`, `ok`, `bozza`, date `aaaa-mm-gg`, `gg-mm-aaaa`, `aaaammgg`. Un numero nudo **non** è un segno. Gruppo = stessa cartella, stessa estensione, stessa radice non vuota, almeno un file con un segno tolto, contenuto non tutto identico. File in ordine di data, più recente per primo; `byte_recuperabili` = somma degli altri. Limite noto: i segni attaccati al nome (`EsempioV2`) non si vedono.

- [ ] **Step 1: test che falliscono**
```rust
for (nome, atteso) in [("lista spesa (1)", ("lista spesa", true)), ("Documento_v2", ("documento", true)),
    ("Documento v2 def", ("documento", true)), ("Foglio PIPPO - Copia", ("foglio pippo", true)),
    ("modulo 2026-12-29", ("modulo", true)), ("IMG_0001", ("img_0001", false)),
    ("elenco 3", ("elenco 3", false)), ("(1)", ("", true)), ("indefinito", ("indefinito", false))] {
    assert_eq!(radice_del_nome(nome), (atteso.0.to_owned(), atteso.1));
}
```
  E: `foto_di_fila_non_sono_versioni` (`IMG_0001.jpg`, `IMG_0002.jpg` → vuoto); `estensioni_diverse_separate`; `tutti_identici_sono_doppioni_non_versioni`; `piu_recente_per_primo`; `radice_vuota_ignorata`; `date_da_sole_ignorate` (`2026-12-01.pdf`, `2026-12-02.pdf` → vuoto).
- [ ] **Step 2:** `cargo test -p disco versioni` → fallisce. **Step 3:** implementa. **Step 4:** ripeti → passa.
- [ ] **Step 5:** commit `feat(disco): versioni dello stesso file (I1)`.

### Task 6: Motore e avvio

**Files:** Create `crates/disco/src/motore.rs`, `crates/disco/tests/processo.rs`, `crates/disco/examples/motore.rs` (chiama solo `esegui`, serve alla prova del processo); Modify `crates/assistente/Cargo.toml`, `crates/assistente/src/main.rs` (inizio di `main`, prima di `prendi_istanza`).

**Interfaces — Consumes:** Task 1–5. **Produces:**
```rust
pub const ARGOMENTO: &str = "--motore-disco";
pub fn esegui(ingresso: impl BufRead + Send + 'static, uscita: impl Write) -> i32;
```
- Un thread legge i comandi, uno lavora; il `Controllo` vero usa `Mutex` + `Condvar`, senza attese attive.
- Sequenza: `Pronto` → `Avvia` → `Avanzamento` al più uno al secondo → `Esito` → uscita 0. `Ferma` → `Esito` con `completo: false`, uscita 0. Stdin chiuso → uscita 0 senza altro. Secondo `Avvia` → `Errore(GiaInCorso)` e si continua. Riga non valida prima di `Avvia` → `Errore`, uscita 2.
- `priorita_bassa()` all'avvio del lavoro.
- In `main`: se il primo argomento è `ARGOMENTO`, `std::process::exit(disco::motore::esegui(...))` prima di tutto il resto.

- [ ] **Step 1: test che falliscono** in `motore.rs` con ingressi finti: `giro_completo` (due file uguali, un gruppo), `pausa_e_ripresa` (in pausa nessun `Avanzamento`), `ferma`, `stdin_chiuso_durante_il_giro` (esce entro 2 s), `secondo_avvia`, `riga_non_valida`, `radice_rifiutata`. In `processo.rs`: avvia l'esempio con pipe vere, manda `Avvia`, legge l'`Esito`; chiude lo stdin e il processo esce da solo.
- [ ] **Step 2: test sul sorgente** `sorgente_in_sola_lettura` in `crates/disco/src/lib.rs`: legge i `.rs` di `src/` tolti i blocchi `#[cfg(test)]` e fallisce se trova, fuori da `indice.rs`, `fs::write`, `remove_`, `rename(`, `File::create`, `create_dir`, `set_len`, `set_permissions`, `.write(true)`, `.append(true)`, `DeleteFile`, `MoveFile`, `SHFileOperation`; ovunque, `TcpStream`, `ureq`, `Command::new`.
- [ ] **Step 3:** `cargo test -p disco` → fallisce. **Step 4:** implementa. **Step 5:** ripeti → passa.
- [ ] **Step 6: test in `main.rs`** `motore_prima_dell_istanza`: legge il sorgente e controlla che `motore::ARGOMENTO` compaia prima di `prendi_istanza`. Collega il ramo.
- [ ] **Step 7:** `cargo test --workspace` e `cargo clippy --workspace --all-targets -- -D warnings` → puliti.
- [ ] **Step 8:** commit `feat(disco): motore avviato da isola con --motore-disco (I1)`.

### Task 7: Misure e chiusura

**Files:** Create `crates/disco/tests/memoria.rs` (`#[ignore]`); Modify `CHANGELOG.md`, `docs/superpowers/test-finale-isola.md`.

- [ ] **Step 1:** prova `memoria_del_giro`: 200.000 file da 1 byte con 20.000 di dimensione ripetuta e `minimo_byte: 1`, in una cartella temporanea che poi si cancella; misura il picco di memoria privata del processo. Atteso ≤ 150 MB. Si lancia a mano: `cargo test -p disco --release --test memoria -- --ignored`, solo con almeno 4 GB di RAM libera e senza altre compilazioni in corso.
- [ ] **Step 2:** isola a riposo, prima e dopo la fetta, con `tools/misura.ps1`: nessuna differenza oltre il rumore. Numeri nel CHANGELOG.
- [ ] **Step 3:** sezione «I1 Agente disco» in `test-finale-isola.md`. Da provare dal vivo: un giro su Download, in sola lettura, controllando 5 gruppi a mano. Da decidere: soglia di 100 KB (D5), elenco dei segni di versione.
- [ ] **Step 4:** `pulizia-build.ps1`, come dopo ogni compilazione.
- [ ] **Step 5:** commit `docs(disco): misure e prove di I1`. Poi revisione finale della fetta con la lente di sicurezza di spec §14.

## Dopo I1
I2 (modulo, pagina, avvisi, «Analizza e proponi») comincia dalla **bozza grafica da far approvare a Paolo**. I3–I5 come da spec §16, un piano per fetta.

### Obblighi per I2
Raccolti dalle revisioni di I1. Il motore di oggi legge soltanto: ciò che qui sotto è un'imprecisione, da quando si può eliminare diventa un file perso. Il piano di I2 riprende ogni voce, o scrive perché no.

**Generico, buono per chiunque installi isola**
- **Dalla configurazione, mai dal codice**: cartelle da leggere, escluse, destinazioni, numero di copie, soglie e collegamenti a servizi esterni. Nessun valore personale come predefinito.
- **Un'esclusa che non esiste più fa rifiutare tutta la richiesta**: I2 lo dice a chi usa isola, con il nome della cartella, e non la toglie in silenzio. Tolta così, si leggerebbe ciò che si voleva tenere fuori.
- **Tre campi nuovi nella `Richiesta`**: cartelle sincronizzate nel cloud segnate a mano (**prima** di qualunque azione), parole che indicano una versione (dipendono dalla lingua), ore sotto cui un file è «recente», con un minimo.
- **Una radice dentro un'esclusa si toglie e le altre si leggono**: l'esito non lo dice, quindi lo mostra I2.
- **`disco.json` illeggibile = modulo fermo**, mai i valori di serie; le protezioni ridotte da fuori si confermano (spec §5 bis).

**Prima di eliminare o spostare un file**
1. **Le librerie di SharePoint sincronizzate fuori da `%OneDrive%` oggi NON risultano `onedrive`**: eliminare lì un file lo toglie anche dal cloud, a tutti. Finché non si riconoscono, su quei file nessuna azione (A14).
2. **`onedrive: false` vuol dire anche «non si sa»** (variabili mancanti o vecchie). Serve un terzo stato, trattato come OneDrive: non si tocca. Lo stesso per le altre cartelle sincronizzate (Google Drive, Dropbox, iCloud). Rimedio da provare su cartelle vere: guardare anche il tag cloud della cartella, che la visita ha già; ma Windows di norma lo nasconde ai programmi, quindi da solo non basta.
3. **Ricalcolare sempre l'impronta di tutte le copie, anche di quella che resta**, senza passare dall'indice: un programma può rimettere data e `ChangeTime`, e un indice alterato fa sembrare identici due file diversi.
4. **Dal ricalcolo al Cestino senza buchi**: tenere aperta la copia che resta, senza condividere scrittura né eliminazione, finché l'altra non è nel Cestino. Il Cestino lavora per percorso: subito prima si ricontrollano identità e percorso finale.
5. **Controllare sui file aperti che due copie non siano lo stesso file** (collegamenti fisici): eliminarne una non libera spazio.
6. **Rifare tutto il perimetro al momento dell'azione**: cartelle vietate, escluse, `.git` sopra, OneDrive, 24 ore. L'esito può avere giorni.
7. **Vale anche per le versioni**: i loro file di norma non sono mai stati aperti, nemmeno per controllare dove stanno davvero.
8. **«Identici» riguarda solo il contenuto principale.** Flussi alternativi, permessi, cifratura EFS e date non si confrontano: se la copia da eliminare ha flussi diversi da `Zone.Identifier` non si propone, o lo si dice.
9. **Quattro casi accettati solo perché si legge**, da riaprire: una radice dentro un repository Git «bare»; un disco fisso montato in una cartella o scelto come radice; la `AppData` di un altro utente spostata con una giunzione; un collegamento fisico a un file che sta in una cartella vietata o esclusa. Lì niente si deve poter proporre o eliminare.
10. **Dischi virtuali che si dichiarano fissi** (unità cloud in streaming): leggerli può scaricare tutto. Ammettere solo NTFS e ReFS, o chiedere conferma (M-2).
11. **Date nel nome e segni di versione**: decidere prima di fare proposte. Oggi documenti periodici, scansioni e serie con la data nel nome risultano versioni.
12. **Cartelle delicate escluse di serie** se si sceglie tutta la cartella utente: `.ssh`, portachiavi, archivi di password e di note.

**La cartella `dati`**
13. **Primo compito di I2: `dati` passa dagli stessi controlli delle radici** (M-1). Oggi basta che sia assoluta: un percorso di rete, una giunzione o un indice che è un collegamento fisico farebbero scrivere altrove. Rifiutarla dentro una radice, e controllare sull'indice aperto che sia un file normale con un nome solo.
14. **`dati` in `%LOCALAPPDATA%`**, mai in una cartella sincronizzata: l'indice contiene i nomi dei file.
15. **Un solo motore per volta** sulla stessa `dati`: due si tolgono a vicenda il file temporaneo. Si perdono solo impronte.
16. **Indice**: decidere la pulizia dei file spariti, che oggi restano coi loro nomi (a 450.000 voci i nuovi non entrano più), e un limite alla dimensione del file: oltre qualche centinaio di MB si ricomincia (M-5).

**Leggere l'esito**
17. **«Nessun doppione» si dice solo con `negati` e `cambiati` a zero**; se no si dice quanti sono. `completo` vuol dire arrivato in fondo, non «visto tutto». I due numeri non si sommano: una cartella persa conta in tutti e due.
18. **Dopo `Ferma`** `completo` può essere vero, se il giro era già finito; e se il lavoro non si ferma entro 1,5 secondi mancano tutti i doppioni del giro. Rimedio: consegnare ogni gruppo appena è pronto.
19. Il più recente di un gruppo di versioni può non essere l'ultimo: i file delle ultime 24 ore non ci sono.
20. `esclusi_dai_tetti` conta file ed è uno solo per doppioni e versioni: per scrivere «e altri N doppioni» servono due campi (F-5). `byte_recuperabili` è del gruppo intero, anche oltre i 100 file mostrati.
21. `VoceFile` non porta l'impronta: serve perché un «No» valga finché il file non cambia, e perché la proposta decada se cambia (spec §10, §14; F-4).
22. **Nomi mostrati a schermo**: togliere i caratteri di controllo e di direzione (`U+202E` fa sembrare un `.exe` un `.pdf`). Per agire si usa il percorso originale.

**Parlare col motore**
23. Avviarlo con `CREATE_NO_WINDOW` e con `--motore-disco` come **primo** argomento: se no parte un'altra isola.
24. Leggere sempre lo stdout, senza sosta: se no il motore si blocca. Gli eventi non hanno il tetto `RIGA_MASSIMA`: un esito può superare 1 MiB.
25. L'errore di `serde` su un evento può citare percorsi: si butta, o si aggiungono al protocollo `evento_da_riga` e `riga_da_comando`.
26. Controllare `versione` in `pronto`: dopo un aggiornamento l'eseguibile può essere un altro. Ogni aggiunta al protocollo alza `VERSIONE`, e i campi nuovi hanno `#[serde(default)]`.
27. Dopo l'`Esito` aspettare che il motore esca da solo prima di chiudere lo stdin, se no l'indice non si ripulisce: visti da 6 a 45 secondi, non è un blocco. Dopo `Ferma` e stdin chiuso leggere subito: a 1,9 secondi si esce comunque.
28. Prima di `installa_all_uscita` chiudere lo stdin del motore e aspettare che esca.
29. Il motore non deve mai aprire tubi: ha lo stesso percorso di isola, e chi riconosce isola da quello si fiderebbe.
30. Le azioni (Cestino) vogliono un ciclo diverso: oggi il motore fa un giro ed esce.

**Con la persona al PC**
31. **Mandare `Pausa` appena torna**: mentre si legge un file grande nessun altro programma può scriverlo (dischi di macchine virtuali, archivi di posta); in pausa il file si chiude. Più avanti un oplock, che lo cede da sé (M-4).
32. In pausa può restare aperta una cartella, e Windows può rifiutare di rinominarla: da risolvere quando la pausa parte da sola.
33. Spiegare quale cartella fa rifiutare la richiesta: basta un'esclusa cancellata, o una radice dentro un repository, e `radice_rifiutata` non dice quale. Una `APPDATA` su un percorso di rete fa rifiutare tutto.
34. Dire quanto dura: da 1 a 3 ms per file da confrontare, con file di un byte. La memoria arriva a 141,9 MB nel caso peggiore provato; `minimo_byte` più alto riduce i candidati.
35. `tools\misura.ps1` somma tutto l'albero dei processi: con un giro in corso i numeri di isola comprendono il motore. `diagnosi.log` invece non lo vede.
