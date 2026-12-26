# H4 — Aggiornamento firmato e giro di benvenuto: piano

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** isola si aggiorna da sola solo con versioni firmate da Paolo, solo quando lo dice lui, e torna indietro se la nuova non parte; chi la installa da zero trova un giro di benvenuto in 5 passi.

**Architecture:** un crate nuovo `aggiornamento` (versioni, manifest firmato, chiavi pubbliche, client a elenco chiuso, scaricamento, scambio dei file, sorvegliante) senza interfaccia, usato da isola e dallo strumento `isola-firma` (crate `firma-rilascio`, mai distribuito). In isola il ponte decide quando controllare e che cosa mostrare; lo scambio avviene in `main`, fuori dal ciclo eventi, con la versione vecchia che resta viva come sorvegliante. Il benvenuto è una vista del pannello.

**Tech Stack:** Rust 2021, Slint 1.18.1 (Skia software), `ring`, `ureq` + `rustls`, `windows-sys` 0.52, GitHub Actions, `gh`.

**Spec:** `docs/superpowers/specs/2026-12-16-assistente-punti-restanti-design.md` §5 (H4), §1 (regole comuni).

## Verifiche sulle pagine ufficiali (lette il 26/12/2026)

Il task che usa un fatto lo ricopia in testa al modulo con URL e data.

| # | Cosa | Esito | Pagina |
|---|---|---|---|
| 1 | Elenco dei rilasci | `GET /repos/{owner}/{repo}/releases`, `per_page` ≤ 100; `draft`, `prerelease`, `tag_name`, `assets[].name`. Le bozze le vede solo chi può scrivere. `Accept: application/vnd.github+json`, `X-GitHub-Api-Version: 2026-03-10` | https://docs.github.com/en/rest/releases/releases · https://docs.github.com/en/rest/about-the-rest-api/api-versions |
| 2 | User-Agent e limiti | User-Agent obbligatorio; 60 richieste l'ora per IP senza token; oltre: 403 o 429 | https://docs.github.com/en/rest/using-the-rest-api/getting-started-with-the-rest-api · …/rate-limits-for-the-rest-api |
| 3 | Host degli asset | `release-assets.githubusercontent.com` documentato per gli asset; `objects.githubusercontent.com` solo in altri elenchi (D6) | https://docs.github.com/en/actions/reference/runners/self-hosted-runners · https://api.github.com/meta |
| 4 | Rinominare un eseguibile in uso | **Non documentato** da `MoveFileExW`: non si cita come fonte, lo dimostra una prova (T3) | https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-movefileexw |
| 5 | `gh` | `release create --draft --target --notes-file --verify-tag --latest=false`; `release edit --draft=false --verify-tag`; `run list --commit --workflow --json status,conclusion,headSha`. `--latest=false` su `edit` e la nascita del tag da una bozza: **non documentati** (D14) | https://cli.github.com/manual/gh_release_create · …/gh_release_edit · …/gh_run_list |
| 6 | Evento `release: published` | `GITHUB_REF` = `refs/tags/<tag>`, `GITHUB_SHA` = commit del tag. Una bozza creata o modificata non fa partire nulla | https://docs.github.com/en/actions/reference/workflows-and-actions/events-that-trigger-workflows#release |
| 7 | Ed25519 in `ring` 0.17 | `UnparsedPublicKey::new(&ED25519, 32 byte)`; `Ed25519KeyPair::from_seed_and_public_key` controlla che le due metà combacino | https://docs.rs/ring/0.17/ring/signature/index.html |
| 8 | scrypt | N = 2^17, r = 8, p = 1 (OWASP) | https://cheatsheetseries.owasp.org/cheatsheets/Password_Storage_Cheat_Sheet.html |

## Decisioni del piano (da riportare a Paolo nel test finale)

**Firma e formato**
- **D1 · `ring` al posto di `ed25519-dalek`/`verify_strict`.** Le chiavi pubbliche sono costanti nostre, mai scelte da chi attacca, e la firma non fa da identificativo: i controlli in più di `verify_strict` (chiavi deboli, malleabilità) non cambiano nulla. `ring` c'è già. *Costo se sbagliata: si cambia una funzione, il formato della firma è lo stesso.*
- **D2 · Un crate condiviso `aggiornamento`** con formato, verifica e **chiavi** (`crates/aggiornamento/src/chiavi.rs`, non in `assistente` come dice la spec): isola, `isola-firma` e la CI verificano con lo stesso codice. La cifratura della chiave privata sta solo in `firma-rilascio`.
- **D3 · Finché Paolo non genera la chiave l'elenco è vuoto** (`CHIAVI: &[[u8; 32]] = &[]`) e l'aggiornamento è inerte: nessuna richiesta, in Informazioni «Gli aggiornamenti automatici non sono ancora attivi.». Nessuna chiave di prova nel sorgente fuori dai test; `isola-firma rilascia` rifiuta un elenco vuoto o senza la propria chiave.
- **D4 · Nomi veri dei file:** `isola-hook.exe`, `itsyhome-gestione.exe`, `assistente.exe` (la spec scrive `gestione.exe`, che non esiste).
- **D5 · Versione** `X.Y.Z` senza suffissi, letta da noi (niente crate): tag diverso da `v3.X.Y` = ignorato. `assistente` passa a 3.0.0.

**Rete**
- **D6 · Indirizzi costruiti da noi** (repo costante, tag e nome dall'elenco chiuso): `browser_download_url` non si usa. Reindirizzamenti seguiti a mano, ≤ 3, solo https, solo `github.com`, `release-assets.githubusercontent.com`, `objects.githubusercontent.com` (quest'ultimo perché lo chiede la spec; il contenuto è comunque verificato).
- **D7 · Controllo nel giro da 5 s dei servizi**, con scadenze in ora Unix (come l'Agenda, D11 di H3): 60 s dopo l'avvio, poi ogni 4 h; dopo un errore di rete fra 30 min. Nessuna sveglia in più.

**Scambio**
- **D8 · Lo scambio si fa in `main`**, a ciclo eventi finito e servizi spenti, dopo aver rilasciato l'istanza unica: lo stesso codice serve «Installa», l'uscita e il ritorno manuale. Il ritorno manuale sposta `.precedente\` in `.aggiornamento\<versione>\` e poi è un'installazione come le altre.
- **D9 · `assistente.exe` è l'ultimo file rinominato** e prima di cominciare si scrive il registro dello scambio in `aggiornamento.json`. Se il PC si spegne a metà, chi riparte capisce dalla propria versione: vecchia → rimette a posto gli altri due, nuova → lo scambio era completo. *Resta scoperto l'istante fra le due rinomine di `assistente.exe`.*
- **D10 · «Esci» mentre la versione nuova è in prova vale «sano»:** se ha risposto a un gesto di Paolo, funziona; senza, uscire entro 20 s farebbe tornare indietro un aggiornamento buono.
- **D11 · Una copia dentro una cartella di compilazione di cargo** (accanto all'eseguibile c'è `.cargo-lock`) **non si aggiorna mai:** in Informazioni «Copia di sviluppo: si aggiorna solo quella installata.». Oggi quella di Paolo gira da `target\release`.
- **D12 · File vecchi ancora in uso** (un `isola-hook.exe` in attesa dentro `.precedente\`): se non si cancellano si spostano in `.scartata\` con un nome nuovo e si riprova a ogni avvio; non bloccano mai lo scambio.

**Strumento**
- **D13 · Frase segreta** letta dalla console con `windows-sys` (`SetConsoleMode` senza eco) invece di `rpassword`, uscito in versione 8.0.0 due giorni fa. Lo zip lo fa `tar.exe` di Windows (percorso assoluto in `System32`): nessun crate `zip`.
- **D14 · Bozza con `--target <commit>` e `--latest=false`; `pubblica` fa prima il push del tag, poi `release edit --draft=false --verify-tag --latest=false`.** `gh` e `git` stanno dietro un'interfaccia con un finto. Da provare al primo rilascio vero.

**Interfaccia**
- **D15 · «Note» apre Impostazioni › Informazioni**, dove le note si leggono per intero. Se ci sono risposte aperte a Claude, «Installa» dalla Coda porta lì, alla conferma.
- **D16 · Tipi di avviso:** «Aggiornamento pronto» anche per «Aggiornamento non valido: scartato» (informazione, una volta per versione); «Aggiornamento non riuscito» per ritorno automatico, scambio non riuscito e copia che non corrisponde al rilascio. Fonte nuova `Fonte::Isola`, modulo `isola` (non è un modulo del registro: `Registro::nome` dice «isola»). I due tipi si accendono con `cfg!(windows)`, non con la costante `WINDOWS`.
- **D17 · Il benvenuto automatico** parte solo se all'avvio, **prima** dell'import dalla v2, mancano sia `assistente.json` sia `assistente.json.rotto`, e mai in prova (`ITSYHOME_ASSISTENTE_DIR`). Se isola si chiude a metà giro, riparte dal saluto. `--benvenuto` lo apre per foto e prove.

## Global Constraints

- **Compilare solo da PowerShell**, con `$env:CARGO_BUILD_JOBS='4'; $env:CARGO_TARGET_DIR='C:\Work\Sviluppo\itsyhome-windows\target\agente'`, la stessa cartella per implementatori e revisori (uno alla volta). **Mai la target predefinita**: da `target\release` girano l'isola di Paolo e gli hook di Claude. In primo piano. Niente `cargo fmt`. Sorgenti con Edit/Write.
- **Sempre `--workspace`, mai `-p`.** Un test solo: `cargo test --workspace --bin assistente <filtro>` o `--lib <filtro>`.
- **Due test a tempo di `claude-hook`** (`senza_isola_esce_in_silenzio`, `barra_stampa_solo_la_riga`) possono cadere al primo avvio di un eseguibile nuovo: si rilancia una volta e lo si scrive nel rapporto.
- **Cancello verde** di ogni task: `cargo test --workspace`; `cargo clippy --workspace --all-targets -- -D warnings`; `python -I .superpowers/sdd/2026-12-25-assistente-h2-avvisi-per-tipo/verifica_permessi.py` → 0.
- **Permessi (§1.6):** un permesso bloccante passa sempre. I corpi dei test protetti non si toccano; una variante nuova di `Fonte` può aggiungere un ramo ai soli aiutanti `arbitro::test::di` e `con_claude::test::voce_di_prova`.
- **Git:** niente stash, push, tag, merge, `add -A`, `commit -a`, `--amend`. `git add` solo dei propri file per nome. `docs/superpowers/specs/2026-12-26-assistente-agente-disco-design.md` è di un'altra sessione: non si tocca.
- **Nessun effetto vero:** nessuna richiesta a GitHub, nessun `gh` né `git push`/`tag` veri, nessuna chiave vera, nessun browser, suono, toast o input. Rete = server finto su 127.0.0.1.
- **La cartella dello scambio è sempre un parametro:** nei test solo `tempfile::tempdir()`, mai derivata da `current_exe()` (che sta in `target\`). I processi finti si fermano solo con la loro maniglia, mai per nome.
- **Prova (`ITSYHOME_ASSISTENTE_DIR`):** aggiornamento spento, tranne verso `ITSYHOME_AGGIORNAMENTO_FINTO=http://127.0.0.1:<porta>`; anche allora le chiavi restano quelle di `chiavi.rs`. Fuori dalla prova la variabile non conta. Benvenuto mai automatico.
- **Piattaforme:** `aggiornamento` e `firma-rilascio` compilano e passano i test ovunque (parti Windows sotto `cfg(windows)` con stub). In `assistente` il ponte sta sotto `#[cfg(any(windows, test))]`; ciò che esiste davvero solo su Windows usa `cfg!(windows)`.
- **`extra` (§1.7)** in `aggiornamento.json` e nei campi nuovi salvati, con prova di andata e ritorno.
- **Log (§1.5):** niente percorsi, note del rilascio, corpi di risposta. Errori = enum con frasi fisse.
- **Codice non ancora chiamato:** `#[allow(dead_code)] // tolto in H4, Task N`. Le ore le passa il chiamante.
- **Leggerezza (§1.2):** a riposo RAM privata ≤ +0,2 MB, CPU media ≤ 0,05 %.
- **CHANGELOG** a ogni task. I commit finiscono con la riga di attribuzione indicata nel **proprio** system-reminder.

### Dipendenze

| Dove | Crate | Nel lock | Perché |
|---|---|---|---|
| `aggiornamento` | `ring` 0.17, `base64` 0.23, `serde`, `serde_json`, `ureq` 3, `rustls` 0.23, `rustls-native-certs` 0.8, `url` =2.5.8, `windows-sys` 0.52 | sì | verifica, impronte, client come `api-google`, eventi e spazio su disco |
| `firma-rilascio` | `scrypt` =0.11.0 (`default-features = false`) | **no** | la frase segreta (spec §5.6); 0.11 usa il `digest` 0.10 già nel lock |
| `firma-rilascio` | `chacha20poly1305` =0.10.1 | **no** | XChaCha20-Poly1305 (spec §5.6): `ring` ha solo il nonce da 12 byte |
| `firma-rilascio` | `zeroize`, `ring`, `serde_json`, `chrono` | sì | chiave in memoria solo durante la firma |

Entrano nel lock anche le loro dipendenze RustCrypto (`pbkdf2`, `salsa20`, `chacha20`, `poly1305`, `aead` e simili): si elencano nel rapporto. Ogni altro pacchetto nuovo: il task si ferma e lo riporta. Nessuna di queste entra in `assistente` (prova in T6).

## Modello delle minacce (OWASP ASVS 5.0 L2 dove applicabile)

| # (spec §5.8) | Difesa | Task → test |
|---|---|---|
| H4-1 rilascio malevolo | firma verificata prima di leggere il JSON | T1 → `firma_estranea_rifiutata`, `json_mai_letto_senza_firma` |
| H4-2 file manomesso | dimensione e SHA-256 in streaming | T2 → `un_byte_cambiato_scarta_il_file` |
| H4-3 versione vecchia | `versione > attuale`, escluse | T1 → `manifest_vecchio_ignorato`, `versioni_escluse` |
| H4-4 altro prodotto | tre campi sotto firma | T1 → `formato_prodotto_piattaforma` |
| H4-5 congelamento | accettata: «Ultimo controllo» visibile | — dichiarata |
| H4-6 enorme o lento | tetti, scadenze, spazio su disco | T2 → `tetti_di_dimensione`, `server_lento_scade`, `spazio_insufficiente` |
| H4-7 nomi che escono dalla cartella | elenco chiuso | T1 → `nomi_di_file_estranei` |
| H4-8 reindirizzamenti | host, https, ≤ 3 | T2 → `reindirizzamenti_solo_in_elenco` |
| H4-9 cambio dopo la verifica | impronta rifatta prima dello scambio | T3 → `file_cambiato_dopo_la_verifica` |
| H4-10 la nuova non parte | sorvegliante | T3 → `nuovo_che_esce`, `nuovo_muto`, `nuovo_sano`, `nuovo_non_eseguibile` |
| H4-11 furto della chiave | file cifrato | T6 → `frase_sbagliata`, `file_senza_chiave_in_chiaro` |
| H4-12 perdita della chiave | copia e rotazione con due chiavi | T1 → `due_chiavi` · procedura nello strumento |
| H4-13 JSON ostile | tetto 1 MB, solo i campi usati | T2 → `elenco_ostile` |
| H4-14 scambio durante un permesso | «Installa» bloccato | T5 → `permesso_blocca_installa` |
| H4-15 note ingannevoli | testo ripulito, ≤ 500, senza collegamenti | T1 → `note_ripulite` |
| Benvenuto: scrivere `settings.json` da solo | solo l'anteprima con conferma di oggi | T8 → `il_giro_non_scrive_settings` |

## Review Focus

1. **L'istanza unica non rilasciata** farebbe uscire subito ogni versione nuova → `rilasciata_si_riprende` (T4).
2. **Prova o build di sviluppo:** niente richieste a GitHub, niente file accanto all'eseguibile, niente benvenuto automatico → `finta_solo_in_prova`, `copia_di_sviluppo_non_si_aggiorna` (T5), `mai_in_prova` (T8).
3. **PC spento a metà scambio** → `ripresa_dopo_interruzione` (T3), per ogni punto di interruzione.
4. **Uscita di Paolo durante la prova della versione nuova** → `esci_in_prova_vale_sano` (T4).
5. **`aggiornamento.json` rovinato o di una versione futura, segnaposto con file spariti:** isola parte sempre, senza scambio → `stato_rovinato_parte_lo_stesso` (T3), `segnaposto_senza_file` (T4).

## Mappa dei file

| File | Task | Cosa |
|---|---|---|
| `crates/aggiornamento/` (nuovo): `lib.rs`, `versione.rs`, `manifest.rs`, `chiavi.rs`, `impronta.rs` | 1 | formato e verifica |
| `…/client.rs`, `scarica.rs`, `server_finto.rs` | 2 | rete |
| `…/stato.rs`, `scambio.rs`, `sorvegliante.rs`, `examples/nuovo_finto.rs` | 3 | scambio |
| `crates/assistente/src/sistema/istanza.rs`, `aggiorna.rs` (nuovo), `main.rs` | 4 | rilascio dell'istanza, avvio e uscita |
| `crates/assistente/src/ponte/con_aggiornamento.rs` (nuovo), `avvisi.rs`, `attenzione.rs`, `ponte/con_avvisi.rs`, `sistema/servizi.rs`, `ui/impostazioni.slint` | 5 | controllo, voci, Informazioni |
| `crates/firma-rilascio/` (nuovo): `main.rs`, `chiave.rs`, `console.rs`, `verifica.rs` | 6 | chiave e verifica |
| `…/rilascia.rs`, `strumenti.rs`, `LEGGIMI.txt`, `.github/workflows/verifica-rilascio.yml`, `README.md` | 7 | rilascio |
| `crates/casa-core/src/config.rs`, `crates/assistente/src/ponte/con_benvenuto.rs`, `ui/guscio/benvenuto.slint` (nuovi), `pannello.rs`, `ui/pannello.slint`, `sistema/menu.rs`, `sistema/servizi.rs` | 8 | benvenuto |
| `CHANGELOG.md`, `docs/superpowers/test-finale-isola.md` | 9 | misure e chiusura |

---

### Task 1: formato, firma e versioni

**Files:** Create `crates/aggiornamento/{Cargo.toml,src/lib.rs,src/versione.rs,src/manifest.rs,src/chiavi.rs,src/impronta.rs}`; Modify `Cargo.toml` (members), `crates/assistente/Cargo.toml` (versione 3.0.0), `Cargo.lock`, `CHANGELOG.md`.

**Interfaces — Produces:**
```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Versione { pub maggiore: u32, pub minore: u32, pub correzione: u32 }   // Display "3.1.0"
impl Versione { pub fn leggi(s: &str) -> Option<Self>; pub fn da_tag(s: &str) -> Option<Self>; pub fn tag(self) -> String }
pub const FILE: [&str; 3] = ["isola-hook.exe", "itsyhome-gestione.exe", "assistente.exe"]; // ordine dello scambio (D9)
pub fn nome_zip(v: Versione) -> String;
pub const MANIFEST: &str = "isola-manifest.json"; pub const FIRMA: &str = "isola-manifest.json.sig";
pub const TETTO_MANIFEST: usize = 64 * 1024; pub const TETTO_FILE: u64 = 64 << 20; pub const TETTO_TOTALE: u64 = 128 << 20;
pub struct FileManifest { pub nome: String, pub dimensione: u64, pub sha256: [u8; 32] }
pub struct Manifest { pub versione: Versione, pub pubblicata: String, pub minima: Versione, pub file: [FileManifest; 3], pub zip: FileManifest, pub note: String }
pub struct Firmato { /* privati */ }
impl Firmato { pub fn manifest(&self) -> &Manifest; pub fn byte(&self) -> &[u8]; pub fn firma(&self) -> &str }
pub fn verifica(byte: &[u8], firma_base64: &str, chiavi: &[[u8; 32]]) -> Result<Firmato, ErroreManifest>;
pub fn ammessa(m: &Manifest, attuale: Versione, escluse: &[Versione]) -> Result<(), NonAmmessa>; // Vecchia, TroppoVecchiaLaMia, Esclusa
pub fn impronta_file(p: &Path, dimensione: u64) -> Result<[u8; 32], ErroreFile>; // si ferma oltre `dimensione`
pub const CHIAVI: &[[u8; 32]] = &[];   // chiavi.rs, al più 2
```

- [ ] **Step 1: test che falliscono.** In `versione.rs`: `leggi` accetta `3.0.0` e `3.12.4`; rifiuta `3.1`, `v3.1.0`, `3.1.0-beta`, `03.1.0`, `3.1.0 `, `+3.1.0`, `3.1.4294967296`; `da_tag` accetta `v3.1.0`, rifiuta `v2.1.2`, `3.1.0`, `v3.1`; `3.10.0 > 3.9.9`. In `manifest.rs` (chiave di prova nata da un seme fisso **dentro** `#[cfg(test)]`): `manifest_buono`, `firma_estranea_rifiutata`, `json_mai_letto_senza_firma` (byte non JSON con firma non valida → `Firma`, non `Formato`), `un_byte_in_piu_rompe_la_firma`, `firma_malformata` (vuota, non base64, 63 e 65 byte; un a capo finale è ammesso), `nessuna_chiave_nessun_manifest`, `due_chiavi` (firma della prima e della seconda valide), `formato_prodotto_piattaforma`, `nomi_di_file_estranei` (`..\x.exe`, `C:\x.exe`, `gestione.exe`, un quarto file, due volte lo stesso, uno mancante), `dimensioni_oltre_i_tetti` (e zero), `impronta_malformata`, `manifest_oltre_64_kb`, `note_ripulite` (caratteri di controllo e bidi via, `http://`, `https://` e `www.` → la parola sparisce, ≤ 500 caratteri, mai un panico su UTF-8), `manifest_vecchio_ignorato`, `minima_non_raggiunta`, `versioni_escluse`, `campi_in_piu_ammessi`. In `chiavi.rs`: `chiavi_senza_prova` (al più 2, nessuna uguale alla pubblica di prova, nessuna ripetuta).
- [ ] **Step 2:** `cargo test --workspace --lib` → falliscono perché il crate non esiste ancora: si scrivono firme con `todo!()`, poi rossi veri.
- [ ] **Step 3: implementare.** Ordine in `verifica`: tetto, base64, firma, poi JSON. Per la pulizia delle note usare `gestione_protocollo::testo_pulito` (dipendenza del workspace, come `claude-hook`).
- [ ] **Step 4:** la versione 3.0.0 in `assistente`; correggere i test che la nominano. Cancello verde.
- [ ] **Step 5: commit** `feat(aggiornamento): manifest firmato e versioni (H4, Task 1)`.

### Task 2: rete e scaricamento

**Files:** Create `client.rs`, `scarica.rs`, `server_finto.rs` in `crates/aggiornamento/src`; Modify `lib.rs`, `CHANGELOG.md`.

**Interfaces — Consumes:** T1. **Produces:**
```rust
pub struct Client; // Debug senza indirizzi
pub fn github() -> Client;
pub fn finto(base: &str) -> Result<Client, String>;           // solo http://127.0.0.1:<porta>, come api_google::finto
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErroreRete { Rete, TroppeRichieste, Servizio(u16), Formato, Reindirizzamento, TroppoGrande }
impl Client {
    pub fn piu_recente(&self) -> Result<Option<Versione>, ErroreRete>;  // non bozza, non prerelease, coi due asset del manifest
    pub fn manifest(&self, v: Versione, chiavi: &[[u8; 32]]) -> Result<Firmato, ErroreAggiornamento>; // versione del manifest == v
}
pub fn scarica(c: &Client, m: &Firmato, in_cartella: &Path, spazio_libero: &dyn Fn(&Path) -> Option<u64>) -> Result<(), ErroreAggiornamento>;
pub enum ErroreAggiornamento { Rete(ErroreRete), Manifest(ErroreManifest), NonValido, Spazio, Disco }
```
- Richieste possibili (enum privato, unico costruttore di indirizzi): elenco `https://api.github.com/repos/paolobets/itsyhome-windows/releases?per_page=20`; asset `https://github.com/paolobets/itsyhome-windows/releases/download/<tag>/<nome>` con `<nome>` in `FILE`, `MANIFEST`, `FIRMA` o `nome_zip(v)` (`isola-3.1.0-windows-x64.zip`: lo chiede solo `isola-firma verifica`, con `Client::scarica_zip(&self, m: &Firmato, in_cartella: &Path)`; isola mai, prova `isola_non_scarica_lo_zip` in T5).
- Configurazione come `api_google::client::agente` (HTTPS, radici del sistema, nessun proxy, `max_redirects(0)`); User-Agent `isola`; intestazioni della verifica 1 solo verso `api.github.com`. Scadenza 20 s; per i file 15 min in tutto.
- `scarica`: scrive `<nome>.parte`, SHA-256 mentre arriva, `sync_all`, poi rinomina; infine salva manifest e firma. Un file già completo con l'impronta giusta non si riscarica. In caso di `NonValido` cancella la cartella della versione. Spazio richiesto: somma delle dimensioni + 32 MB.

- [ ] **Step 1: test che falliscono** (server finto `TcpListener` su 127.0.0.1, come in `api-google`): `sceglie_la_piu_alta` (mescola v1, v2, bozza, prerelease, `v3.10.0` contro `v3.9.0`, un rilascio senza `.sig`), `elenco_ostile` (oltre 1 MB, non JSON, tipi sbagliati, 200 voci: nessun panico), `limite_raggiunto` (403 e 429 → `TroppeRichieste`), `manifest_di_un_altra_versione`, `scarica_tre_file`, `un_byte_cambiato_scarta_il_file`, `piu_corto_e_piu_lungo`, `tetti_di_dimensione`, `server_lento_scade` (scadenza accorciata da un costruttore di prova), `spazio_insufficiente` (nessuna richiesta parte), `riprende_senza_riscaricare`, `reindirizzamenti_solo_in_elenco` (funzione pura `prossimo(da, location) -> Result<Url, ErroreRete>`: `http://`, `evil.example`, `github.com.evil.example`, utente e password nell'URL, porta diversa da 443, quarto salto; relativo ammesso), `client_vero_configurato`, `proxy_dell_ambiente_ignorato`, `sorgente_una_sola_lettura` (come `api-google`: in `client.rs` una sola GET, nessun altro metodo, nessun altro file usa `ureq`).
- [ ] **Step 2:** rossi; **Step 3:** implementare; **Step 4:** cancello verde.
- [ ] **Step 5: commit** `feat(aggiornamento): client a elenco chiuso e scaricamento verificato (H4, Task 2)`.

### Task 3: stato, scambio e sorvegliante

**Files:** Create `stato.rs`, `scambio.rs`, `sorvegliante.rs` in `crates/aggiornamento/src`, `crates/aggiornamento/examples/nuovo_finto.rs`; Modify `lib.rs`, `CHANGELOG.md`.

**Interfaces — Consumes:** T1. **Produces:**
```rust
pub struct Stato { pub ultimo_controllo: Option<i64>, pub pronta: Option<Versione>, pub al_prossimo_avvio: Option<Versione>,
    pub escluse: Vec<Versione>, pub scambio: Option<ScambioInCorso>, pub propria_verificata: Option<Versione>, pub extra: serde_json::Map<String, Value> }
pub struct ScambioInCorso { pub da: Versione, pub a: Versione }
impl Stato { pub fn leggi(cartella_dati: &Path) -> Stato; pub fn salva(&self, cartella_dati: &Path) -> io::Result<()> } // aggiornamento.json, scrittura atomica
pub struct Cartelle { /* app */ } // nuova(app: PathBuf); app(), pronta(v), precedente(), scartata()
pub trait Rinomina { fn rinomina(&self, da: &Path, a: &Path) -> io::Result<()>; } pub struct RinominaVera;
pub fn scrivibile(app: &Path) -> bool;  pub fn di_sviluppo(app: &Path) -> bool; // D11
pub fn verifica_cartella(dir: &Path, chiavi: &[[u8; 32]]) -> Result<Firmato, ErroreAggiornamento>; // firma e impronte dei 3 file, sul disco
pub enum EsitoInstalla { Sano, TornatoIndietro, NonFatto(ErroreScambio) }
pub struct Installazione<'a> { pub cartelle: &'a Cartelle, pub dati: &'a Path, pub da: Versione, pub a: Versione, pub chiavi: &'a [[u8; 32]],
    pub evento: &'a str, pub limite: Duration /* 90 s */, pub rinomina: &'a dyn Rinomina }
pub fn installa(i: &Installazione) -> EsitoInstalla;       // rifà le impronte, scambia, avvia `--dopo-aggiornamento`, sorveglia, eventuale ritorno
pub fn riprendi(c: &Cartelle, dati: &Path, propria: Versione, r: &dyn Rinomina) -> Ripresa; // Niente, RimessoAPosto, Completato
pub fn prepara_ritorno(c: &Cartelle, dati: &Path, chiavi: &[[u8; 32]]) -> Result<Versione, ErroreAggiornamento>; // D8; esclude l'attuale
pub fn pulisci(c: &Cartelle, tieni: Option<Versione>);      // .scartata e versioni vecchie in .aggiornamento, errori ignorati
pub struct EventoSano; // crea(nome), segnala(nome) -> bool
```
- Dopo `TornatoIndietro` la versione `a` va fra le escluse, i file nuovi in `.scartata\`; **riavviare la vecchia** (`--aggiornamento-fallito <a>`) spetta a chi chiama (T4), con `cartelle.app()/assistente.exe`.
- Il manifest e la firma della versione vecchia vanno in `.precedente\` coi file; mancare non è un errore.
- **Un solo scrittore di `aggiornamento.json` per volta:** durante la prova scrive solo il sorvegliante (a `Sano` toglie `scambio` e `pronta`). Ogni scrittura rilegge il file e cambia solo i propri campi.
- Il nuovo si ferma solo con la maniglia del `Child`. Attesa con `WaitForMultipleObjects` su evento e processo.

- [ ] **Step 1: test che falliscono** di `stato.rs`: `andata_e_ritorno_con_extra`, `stato_rovinato_parte_lo_stesso` (non JSON, tipi sbagliati, versione malformata: campo a zero, gli altri restano; file assente). Di `scambio.rs` (tempdir, `Rinomina` che fallisce alla n-esima): `scambio_riuscito`, `errore_a_ogni_passo_torna_come_prima` (per ogni n: i tre file originali al loro posto, byte uguali), `file_cambiato_dopo_la_verifica` (nessuna rinomina), `ripresa_dopo_interruzione` (interruzione simulata dopo ogni rinomina, ripresa sia dalla versione vecchia sia dalla nuova), `precedente_in_uso_non_blocca` (Windows: file aperto senza `FILE_SHARE_DELETE`), `ritorno_manuale_scambia_le_versioni`, `ritorno_con_precedente_manomesso`, `copia_di_cargo_riconosciuta`.
- [ ] **Step 2: test del sorvegliante** (solo Windows, `nuovo_finto.exe` copiato in tempdir coi tre nomi, evento con nome unico per prova, limite 2 s): `nuovo_sano`, `nuovo_che_esce` (codice 1 e codice 0), `nuovo_muto`, `nuovo_non_eseguibile` (file di testo: `avvia` fallisce → ritorno), `rinomina_mentre_gira` (il file «vecchio» è un `nuovo_finto` vivo: la rinomina riesce; dimostra la verifica 4). `nuovo_finto` legge il comportamento da un file accanto a sé; la strada per trovarlo è quella di `aiutante_prova` in `claude-hook`.
- [ ] **Step 3:** implementare; **Step 4:** cancello verde, suite due volte (test con processi).
- [ ] **Step 5: commit** `feat(aggiornamento): scambio con ritorno e sorvegliante (H4, Task 3)`.

### Task 4: avvio, uscita e istanza unica

**Files:** Create `crates/assistente/src/sistema/aggiorna.rs`; Modify `sistema/istanza.rs`, `sistema/mod.rs`, `main.rs`, `Cargo.toml`, `CHANGELOG.md`.

**Interfaces — Consumes:** T3, `avvio::cartella_locale`, `istanza::nome`. **Produces:**
```rust
impl Istanza { pub fn su_richiamo(&mut self, f: impl Fn() + Send + 'static); pub fn rilascia(self); } // il thread si ferma con un secondo evento, poi le maniglie si chiudono
pub enum Avvio { Normale, DopoAggiornamento, Fallito(Versione) }
pub fn avvio(argomenti: &[String]) -> Avvio;
pub fn nome_evento_sano(cartella_prova: Option<&OsStr>) -> Option<String>; // Local\isola-sano-<SID>, in prova con l'impronta della cartella
pub fn da_installare_all_avvio(s: &Stato, propria: Versione, c: &Cartelle) -> Option<Versione>;
pub struct Sano; impl Sano { pub fn pronta(&self); pub fn all_uscita(&self) }     // segnala una volta sola
pub fn chiedi_installazione(v: Versione); pub fn richiesta() -> Option<Versione>; // la legge `main` a ciclo eventi finito
```
- Con `--dopo-aggiornamento` niente `riprendi` e nessuna scrittura di `aggiornamento.json` finché non è passato `Sano::pronta` da almeno 5 s: comanda il sorvegliante (prova `in_prova_non_scrive_lo_stato`).
- `main`: presa l'istanza → `riprendi` → se c'è il segnaposto (`al_prossimo_avvio`) e la cartella si verifica: rilascia l'istanza e `installa` **prima** di `BackendSelector`; `Sano` → esce; altrimenti riprende l'istanza e parte normale con la voce del fallimento. Il segnaposto si toglie **prima** di scambiare: mai un ciclo.
- A ciclo eventi finito, dopo gli spegnimenti di oggi e fatti cadere pillola e `CasaService`: se c'è una richiesta, `rilascia` e `installa`. `TornatoIndietro`/`NonFatto` → avvia la vecchia con `--aggiornamento-fallito <v>`.
- «Sano» (20 s senza errori): un `Timer` singolo 20 s dopo `pillola.show()`, che segnala se la configurazione si è letta e, con Claude collegato, il tubo è in ascolto; se una condizione manca non segnala. Alla fine del ciclo eventi con «Esci»: `all_uscita` (D10).

- [ ] **Step 1: test che falliscono:** `rilasciata_si_riprende` (presa, `su_richiamo`, `rilascia`, di nuovo `prendi` → `Some`; e il richiamo vecchio non arriva più), `argomenti_di_avvio` (versione malformata → `Normale`), `nome_del_sano_diverso_in_prova`, `segnaposto_senza_file`, `segnaposto_della_versione_attuale` (→ `None`), `segnaposto_escluso`, `esci_in_prova_vale_sano`, `senza_argomento_non_segnala`, `richiesta_letta_una_volta`.
- [ ] **Step 2:** implementare; il test esistente dell'istanza resta com'è salvo `let mut`.
- [ ] **Step 3: prova a due processi** (Windows, tempdir, solo finti): `nuovo_finto` in un modo che prende l'istanza col nome dato; dopo `rilascia` parte e segnala, senza `rilascia` esce. Cancello verde.
- [ ] **Step 4: commit** `feat(assistente): avvio, uscita e istanza per l'aggiornamento (H4, Task 4)`.

### Task 5: controllo, voci e Informazioni

**Files:** Create `crates/assistente/src/ponte/con_aggiornamento.rs`; Modify `ponte.rs`, `avvisi.rs`, `attenzione.rs`, `arbitro.rs` (aiutante di prova), `ponte/con_avvisi.rs`, `moduli/registro.rs`, `sistema/servizi.rs`, `main.rs`, `finestra_impostazioni.rs`, `ui/impostazioni.slint`, `CHANGELOG.md`.

**Interfaces — Consumes:** T1–T4. **Produces:**
```rust
impl Ponte {
    pub fn aggiornamento_usa(&self, cartelle: Cartelle, dati: PathBuf, in_prova: bool, finto: Option<String>);
    pub fn aggiornamento_giro(&self);                 // da Servizi::controlla; _alle(unix) nei test
    pub fn aggiornamento_controlla_ora(&self);
    pub fn aggiornamento_installa(&self);             // conferma se ci sono risposte aperte (D15)
    pub fn aggiornamento_torna_indietro(&self);
    pub fn aggiornamento_all_uscita(&self);           // scrive il segnaposto se c'è una versione pronta
    pub(crate) fn riempi_informazioni(&self, f: &FinestraImpostazioni);
}
```
- Lavoro in un thread `aggiornamento` a bassa priorità (`THREAD_MODE_BACKGROUND_BEGIN`), uno alla volta, dietro un lanciatore finto come `con_google::avvia_lavoro`. Dopo un controllo riuscito, se `propria_verificata` non è la versione attuale, il punto 8 della spec §5.5.
- Inerte senza chiavi (tranne col finto, in prova), per copia di sviluppo, fuori da Windows. Cartella non scrivibile: si controlla ma non si scarica.
- «Installa» e «Torna alla …» si bloccano con un permesso di Claude in attesa e si riabilitano da soli quando si risolve; il blocco si ricontrolla al momento del clic. Le risposte aperte chiedono conferma in tutti e due i casi.
- All'avvio, se `pronta` c'è ancora (Windows riavviato senza «Esci») e la cartella si verifica, la voce torna senza riscaricare; se non si verifica, `pronta` si toglie (prova `pronta_sopravvive_al_riavvio`). La verifica gira nel thread, non all'avvio dell'interfaccia.
- **Testi** (Informazioni, sotto il nome e la versione, sopra «Dettagli tecnici»): titolo «Aggiornamenti»; «3.1.0 è pronta» + note + «Installa»; «Installa quando Claude non aspetta» (spento); «Le risposte aperte a Claude si chiudono: rispondi dal terminale.» con «Installa lo stesso» e «Annulla» (fuoco); «Scarico la 3.1.0…»; «isola è aggiornata.»; «Ultimo controllo alle 14:02» (altro giorno: «il 24/12 alle 14:02»; mai: «Non ho ancora controllato.») + «Controlla ora»; «Non riesco a raggiungere GitHub. Riprovo più tardi.»; «Aggiornamento non valido: scartato.»; «C'è la versione 3.1.0: scaricala da GitHub.» (cartella non scrivibile); «Versione precedente: 3.0.1» + «Torna alla 3.0.1», che chiede conferma: «isola si riavvia con la 3.0.1.» «Torna alla 3.0.1» / «Annulla». Le due frasi inerti sono in D3 e D11. Fuori da Windows: «Le versioni nuove sono su GitHub.».
- **Voci** (`Fonte::Isola`, id `isola.aggiornamento` e `isola.aggiornamento-fallito`): «isola 3.1.0 è pronta» [Installa] [Note]; «L'aggiornamento a 3.1.0 non è partito: sei tornato alla 3.0.2.» [Archivia]; «Aggiornamento non installato» col motivo fisso [Archivia]; «Questa copia di isola non corrisponde al rilascio 3.0.0» [Archivia].

- [ ] **Step 1: test che falliscono:** `primo_controllo_dopo_60_secondi_poi_ogni_4_ore`, `dopo_un_errore_fra_30_minuti`, `ritorno_dalla_sospensione_controlla_una_volta`, `inerte_senza_chiavi`, `finta_solo_in_prova`, `copia_di_sviluppo_non_si_aggiorna`, `fuori_da_windows_nessun_tipo_di_avviso`, `pronta_mette_la_voce_una_volta`, `permesso_blocca_installa` (e si riabilita; permesso arrivato fra mostra e clic), `risposte_aperte_chiedono_conferma`, `installa_chiude_il_ciclo_con_la_richiesta` (nessun processo vero), `all_uscita_scrive_il_segnaposto`, `non_valido_una_volta_per_versione`, `propria_versione_non_corrispondente`, `cartella_non_scrivibile_non_scarica`, `ritorno_manuale_solo_se_c_e`, `nessun_percorso_nei_log`; in `test_ui.rs` nuovi: la sezione a 620 × 560 e alla larghezza minima senza testo tagliato, con ruoli e nomi per Narrator e l'ordine di Tab, errori lunghi compresi, `AboutSlint` sempre visibile.
- [ ] **Step 2:** implementare; aggiornare i test di H2 che danno per spenti i due tipi (`avvisi.rs:197`, `:913`, `:970`).
- [ ] **Step 3:** foto della sezione nei cinque stati (backend di prova) in `misure-h4/`, guardate e descritte nel rapporto. Cancello verde.
- [ ] **Step 4: commit** `feat(assistente): controllo, voci e Informazioni per l'aggiornamento (H4, Task 5)`.

### Task 6: `isola-firma`, chiave e verifica

**Files:** Create `crates/firma-rilascio/{Cargo.toml,src/main.rs,src/chiave.rs,src/console.rs,src/verifica.rs}`; Modify `Cargo.toml`, `Cargo.lock`, `CHANGELOG.md`.

**Interfaces — Consumes:** T1, T2. **Produces:**
```rust
pub struct ChiavePrivata; // senza Debug del seme, azzerata al Drop
impl ChiavePrivata { pub fn genera() -> Result<Self, String>; pub fn pubblica(&self) -> [u8; 32]; pub fn firma(&self, byte: &[u8]) -> String /* base64 + '\n' */ }
pub fn cifra(k: &ChiavePrivata, frase: &str) -> Result<Vec<u8>, String>;
pub fn decifra(file: &[u8], frase: &str) -> Result<ChiavePrivata, ErroreChiave>; // Formato, FraseSbagliata
pub trait Console { fn frase(&self, domanda: &str) -> Result<Zeroizing<String>, String>; fn dici(&self, riga: &str); }
```
- File: JSON `{ "formato": 1, "kdf": "scrypt", "n": 17, "r": 8, "p": 1, "sale": b64(16), "nonce": b64(24), "pubblica": b64, "cifrato": b64 }`; intestazione autenticata come dati associati. In lettura i parametri devono essere **esattamente** questi (niente N scelto dal file). Permessi: cartella dell'utente, file creato con `create_new`.
- Binario `isola-firma`: `genera-chiave [--file <p>]`, `verifica <cartella|v3.X.Y>`; codice 0 solo se tutto torna. `verifica <tag>` scarica col client di T2 in una cartella temporanea, zip compreso. Con `CHIAVI` vuoto: «Nessuna chiave pubblica in chiavi.rs.» e codice 1.
- `genera-chiave` stampa la riga da incollare in `chiavi.rs`, dove sta il file, e «Copia questo file su una chiavetta USB: senza il file o senza la frase non potrai più firmare aggiornamenti.».

- [ ] **Step 1: test che falliscono:** `andata_e_ritorno`, `frase_sbagliata`, `file_senza_chiave_in_chiaro`, `parametri_diversi_rifiutati`, `file_troncato_o_cambiato` (ogni byte), `frase_corta_o_diversa` (15 caratteri; seconda diversa), `non_sovrascrive`, `firmato_dallo_strumento_accettato_da_isola` (test incrociato con `aggiornamento::verifica`), `verifica_cartella_buona_e_manomessa`, `debug_senza_segreti`, `isola_senza_lo_strumento` (`crates/assistente/Cargo.toml` non nomina `firma-rilascio`, `scrypt`, `chacha20poly1305`). I test usano N piccolo solo con un costruttore `#[cfg(test)]`, più **uno** coi parametri veri.
- [ ] **Step 2:** implementare; **Step 3:** cancello verde, elenco dei pacchetti entrati nel lock nel rapporto.
- [ ] **Step 4: commit** `feat(firma-rilascio): chiave cifrata e verifica (H4, Task 6)`.

### Task 7: `isola-firma`, rilascio, CI e README

**Files:** Create `crates/firma-rilascio/src/{rilascia.rs,strumenti.rs}`, `crates/firma-rilascio/LEGGIMI.txt`, `.github/workflows/verifica-rilascio.yml`; Modify `main.rs`, `README.md`, `CHANGELOG.md`.

**Interfaces — Consumes:** T1, T6. **Produces:** `trait Strumenti { fn esegui(&self, programma: Programma, argomenti: &[&str], cartella: &Path) -> Result<Uscita, String>; }` con `enum Programma { Git, Gh, Cargo, Tar }` e un finto che registra i comandi; `rilascia(v, &dyn Strumenti, &dyn Console, …)`, `pubblica(v, rendi_latest: bool, …)`.
- `rilascia`: i controlli della spec §5.6 in quest'ordine, ognuno con la sua frase, **prima** di compilare e di chiedere la frase segreta: ramo `v3-assistente` pulito (i file non tracciati si elencano e non bloccano: il worktree parte dal commit) e allineato con `origin` dopo `git fetch`; versione del `Cargo.toml` del commit; sezione `## [3.1.0]` nel CHANGELOG; tag assente in locale e su `origin`; CI `v3-build.yml` `completed`/`success` su quel commit; chiave pubblica della chiave privata presente in `CHIAVI`. Poi worktree temporaneo, `cargo build --release --locked -p assistente -p gestione -p claude-hook` con `CARGO_TARGET_DIR` suo, tre file + zip (`LEGGIMI.txt` compreso), manifest, firma, autoverifica, tag annotato locale, bozza (D14). Se qualcosa fallisce dopo, toglie il tag locale che ha creato e il worktree suo, e lo dice.
- `pubblica`: mostra il riepilogo e chiede di scrivere la versione per confermare; riverifica la bozza scaricata con `gh release download`; push del solo tag; pubblica.
- Workflow: `on: release: types: [published]`, `permissions: contents: read`, `windows-latest`, `if: startsWith(github.ref_name, 'v3.')`, il tag passa da `env:`, mai interpolato nello script (iniezione); esegue `cargo run --release --locked -p firma-rilascio -- verifica "$env:TAG"`. Nessun segreto.
- `LEGGIMI.txt`: scompatta in `%LOCALAPPDATA%\Programs\isola\`, avvia `assistente.exe`, SmartScreen («Ulteriori informazioni» › «Esegui comunque») e perché compare, dove si toglie. README: isola (v3) contro ItsyHome v2, installazione, come si verifica un rilascio, che la v2.1.2 resta «Latest».

- [ ] **Step 1: test che falliscono** (solo `Strumenti` finto): `un_controllo_fallito_ferma_tutto` (tabella, uno per controllo: nessuna compilazione, nessuna frase chiesta), `ci_in_corso_o_rossa`, `comandi_della_bozza` (argomenti esatti, `--draft`, `--latest=false`, `--target <sha>`), `pubblica_prima_il_tag`, `rendi_latest_solo_se_chiesto`, `fallimento_dopo_il_tag_pulisce`, `mai_la_chiave_negli_argomenti`, `manifest_prodotto_accettato_da_isola`, `sha_dello_zip_nel_manifest`, `workflow_senza_scritture` (legge il file: solo `contents: read`, nessun `secrets.`, nessun `${{` dentro `run:`).
- [ ] **Step 2:** implementare; **Step 3:** cancello verde.
- [ ] **Step 4: commit** `feat(firma-rilascio): bozza, pubblicazione e verifica in CI (H4, Task 7)`.

### Task 8: giro di benvenuto

**Files:** Create `crates/assistente/src/ponte/con_benvenuto.rs`, `crates/assistente/ui/guscio/benvenuto.slint`; Modify `crates/casa-core/src/config.rs`, `avvio.rs`, `main.rs`, `pannello.rs`, `ponte.rs`, `ponte/con_claude.rs` (solo la sospensione), `ui/pannello.slint`, `ui/impostazioni.slint`, `sistema/menu.rs`, `sistema/servizi.rs`, `CHANGELOG.md`.

**Interfaces — Produces:** `Config::benvenuto: String` (`""` = mai chiesto, `da-fare`, `completato`, `saltato`; altro = come `""`); `avvio::installazione_nuova(dir: &Path) -> bool` (chiamata prima di `importa_se_serve`; se non si riesce a sapere → `false`); `Ponte::benvenuto_apri()`; `Comando::Benvenuto` («Giro di benvenuto», dopo «Informazioni», nel «⋯» e nel menu dell'icona); in Informazioni il pulsante «Rifai il giro» (unica strada fuori da Windows).
- Vista `benvenuto` del guscio come da spec §5.11: testi della spec alla lettera, puntini, «Indietro»/«Avanti»/«Salta il giro», Esc = Salta, fuoco iniziale sul pulsante principale, il pannello non si chiude al clic fuori mentre il giro è aperto e la barra bassa resta nascosta. Movimento ridotto rispettato.
- Passo 2: «Vedi cosa scrivo» apre Impostazioni › Agenti sull'anteprima di oggi (`PUNTO_CLAUDE`), il giro resta al suo passo. Già collegato: «Claude Code è già collegato.» Passo 3: interruttori veri dei moduli spegnibili presenti (`moduli::modulo::descrizione`), effetto subito. Passo 4: stato vero delle scorciatoie («attiva», «occupata da un'altra app»); niente Riscrivi (H5). Passo 5: interruttore «Avvia isola con Windows» acceso; si scrive **solo** con «Inizia», mai con «Salta». Rifacendo il giro l'interruttore mostra lo stato vero.
- Un permesso bloccante sospende la vista (§1.6): si vede il permesso col fuoco su «Nega», poi il giro torna allo stesso passo.

- [ ] **Step 1: test che falliscono:** `installazione_nuova_prima_dell_import`, `con_la_configurazione_niente_giro`, `con_il_file_rotto_niente_giro`, `mai_in_prova`, `benvenuto_conserva_extra`, `salta_e_completa_si_ricordano`, `chiusa_a_meta_riparte`, `il_giro_non_scrive_settings` (tutti i passi con «Avanti», «Salta» e «Vedi cosa scrivo»: file di prova identico byte per byte), `senza_claude_lo_dice`, `moduli_del_passo_3`, `avvio_con_windows_solo_con_inizia`, `permesso_passa_sul_benvenuto` (fuoco su «Nega», armamento 600 ms, ritorno al passo; un Invio dato in quell'istante non consente), `clic_fuori_non_chiude`, `voce_nel_menu`; in `test_ui.rs`: i cinque passi a 800 × 340 senza testo tagliato, ordine di Tab, nomi per Narrator.
- [ ] **Step 2:** implementare; **Step 3:** foto dei cinque passi in `misure-h4/`, guardate. Cancello verde.
- [ ] **Step 4: commit** `feat(assistente): giro di benvenuto (H4, Task 8)`.

### Task 9: chiusura

- [ ] **Step 1: revisione finale** (coordinatore): due revisori su tutta la fetta, funzioni e testi · sicurezza (ASVS 5.0 L2, tabella delle minacce); una sola ondata di correzioni e una ri-revisione.
- [ ] **Step 2: misure** come in H3 (build release in `target\agente`, 4 giri da 3 corse da 60 s, ordine che ruota): BASE `bdddd11`; H4 inerte; H4 col server finto e un controllo già fatto. Soglie §1.2. Peso dei tre eseguibili.
- [ ] **Step 3: documenti:** CHANGELOG; in `test-finale-isola.md` la sezione H4 con «Da provare» (tutto il «Dal vivo» di §5.9, chiave e primo rilascio passo per passo, benvenuto da zero), «Da sapere», «Da decidere» («Latest» alla 3.x), le decisioni D1–D17 e i Ruling. Commit `docs: chiusura di H4, misure e test finale (H4, Task 9)`.
- [ ] **Step 4** (coordinatore): scansione dei commit, push di `v3-assistente`, CI sui tre sistemi, pulizia di `target\agente`.
