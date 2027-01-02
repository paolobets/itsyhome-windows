# I2 Agente disco — configurazione, pagina, proposte e prime azioni: piano

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** da isola si scelgono le cartelle, si leggono le proposte del motore e, solo con un sì, si spostano file sullo stesso disco o si mettono nel Cestino, potendo tornare indietro.

**Architecture:** il motore di I1 resta in sola lettura e impara a dire di più (protocollo 2). Le azioni stanno in un crate a parte, `disco-azioni`, in un processo suo (`assistente.exe --azioni-disco`), che ricontrolla tutto da sé prima di toccare un file. Isola tiene configurazione, proposte e registro in `agente_disco/`, li mostra con il modulo `disco` e avvia i due processi.

**Tech Stack:** Rust 2021, Slint 1.18.1, `serde`, `ring`, `windows-sys` 0.52, `windows` 0.62.2 (COM della shell). Nessun crate esterno nuovo.

**Spec:** `docs/superpowers/specs/2026-12-26-assistente-agente-disco-design.md` §3, §5, §5 bis, §6, §9.6–9.7, §10–§15, §16 (I2). Obblighi: `2026-12-29-assistente-i1-agente-disco-motore.md`, «Dopo I1» (qui citati come **O1…O35**). Aspetto: bozza approvata il 30/12, versione **A** (elenco + dettaglio), `.superpowers/ux/disco/bozza.html`.

## Global Constraints
- **Nessuna strada elimina o sposta senza un sì dato in pagina.** Eliminare = Cestino, sempre con seconda conferma che ripete quanti file e quanti GB. Se il Cestino non lo accetta, il file resta dov'è.
- **Il crate `disco` resta in sola lettura**: `sorgente_in_sola_lettura` e l'elenco delle dipendenze restano verdi; `disco-azioni` non è mai una sua dipendenza.
- **Generico (A18)**: nel codice nessun percorso, unità, host, nome o servizio di una persona.
- **Nel cloud, o non si sa: nessuna azione** (A14, O1, O2). Una destinazione nel cloud si rifiuta in I2.
- Mai: cartelle di sistema, escluse, repository git, collegamenti, file delle ultime 24 ore, file aperti da altri.
- Percorsi e nomi solo in `disco.json`, nel registro e a schermo; mai in `diagnosi.log`, `Debug`, notifiche di Windows, codici d'errore.
- Modulo **spento di serie**. A riposo nessun processo in più e nessun timer continuo: solo la sveglia del ponte.
- Un solo pulsante bianco per vista; colori e misure solo da `Tema`; ogni comando raggiungibile da tastiera e detto da Narrator; `chiede-movimento` sui pulsanti che nascono sotto il puntatore.
- Codice Windows sotto `cfg(windows)` con stub; `cargo test --workspace` e `cargo clippy --workspace --all-targets -- -D warnings` verdi sui 3 sistemi. Il modulo esiste solo su Windows.
- API di Windows: pagina ufficiale citata in testa al modulo con la data.
- Prove solo in cartelle temporanee, mai file veri, rete o `target\release`. Il Cestino vero si prova solo su GitHub Actions, con lo stesso schema «GIRA» di `aggiornamento`.
- Commit locali; push solo col sì di Paolo.

## Review Focus
1. **Il file cambia fra la proposta (anche di giorni fa) e il sì**: la proposta decade e lo dice; niente si muove. → Task 3, Task 5
2. **File troppo grande per il Cestino, o disco senza Cestino**: Windows lo eliminerebbe per sempre; deve restare al suo posto. → Task 3
3. **Doppio clic o Invio ripetuto su «Sì»**: una sola azione, e la proposta dopo non riceve il secondo clic. → Task 8
4. **Isola chiusa o PC spento a metà di un gruppo**: al riavvio il registro dice il vero su ogni file. → Task 3, Task 4
5. **Cartella esclusa rinominata**: niente giro, e la pagina dice quale cartella manca. → Task 1, Task 7

## Decisioni del piano
- **D1 · Due processi.** La spec §5 fa eseguire le azioni al motore: qui le fa lo stesso eseguibile con un altro argomento. Così «il motore non scrive» resta dimostrato da una prova (O30).
- **D2 · Cosa sa fare I2:** installer e doppioni nel Cestino, scaricati spostati per categoria, versioni solo mostrate. «Grandi e fermi» e l'archiviazione su altri dischi: I3.
- **D3 · Destinazioni in I2:** solo cartelle su un disco fisso del PC. Altri dischi e rete si rifiutano con «Per ora solo cartelle su questo PC.» Si propone di spostare solo se file e destinazione stanno sullo stesso **volume**.
- **D4 · Niente comandi finti:** modalità, numero di copie, Claude, regole e memoria esterna non compaiono finché non funzionano. `disco.json` ha già `copie` (di serie 2) per non cambiare formato.
- **D5 · Cloud (O1, O2):** `CfGetSyncRootInfoByHandle` dice se una cartella sta sotto una radice sincronizzata, SharePoint compreso. Fallisce anche quando non c'è: solo l'errore «non sotto una radice» vale no; ogni altro errore vale **non si sa**. Si sommano le variabili `OneDrive*` e le cartelle segnate a mano.
- **D6 · Date nel nome (O11):** una data conta come versione solo insieme a un altro segno. «elenco 2026-11-01» e «elenco 2026-12-01» sono documenti diversi. Da confermare al test finale.
- **D7 · Cestino:** `IFileOperation` con `FOFX_RECYCLEONDELETE | FOFX_EARLYFAILURE | FOF_NOERRORUI | FOF_NOCONFIRMATION | FOF_SILENT`; in `PreDeleteItem`, senza `TSF_DELETE_RECYCLE_IF_POSSIBLE` si risponde errore e tutto si ferma. In `PostDeleteItem` un `psiNewlyCreated` nullo vuol dire eliminato per sempre: esito a sé, mai «fatto». Un file per operazione.
- **D8 · Spostare:** rinomina sull'handle aperto (`FILE_RENAME_INFO`, `ReplaceIfExists` falso): si muove proprio il file controllato, mai sopra un altro.
- **D9 · Installer:** si propone solo se nome e versione del file (`VERSIONINFO`) coincidono con un programma in `Uninstall` (HKLM a 64 e 32 bit, HKCU) alla stessa versione o più nuova. Nome uguale, non «simile». La firma non si guarda: non cambia la proposta.
- **D10 · Configurazione toccata da fuori:** isola tiene in `disco-confermata.json` l'ultima che ha scritto lei. All'avvio le confronta: una protezione ridotta ferma il modulo finché non si conferma o si torna indietro.
- **D11 · Quando parte:** 10 minuti senza input, corrente collegata, nessun Focus né schermo intero, almeno 2 GB di RAM disponibile. Se si torna al PC: `Pausa`; dopo altri 10 minuti `Riprendi`.

## File
| File | Responsabilità |
|---|---|
| `crates/disco-protocollo/src/lib.rs` | protocollo 2 del motore |
| `crates/disco-protocollo/src/azioni.rs` | ordini ed esiti delle azioni |
| `crates/disco/src/{perimetro,scorri,sistema,versioni,indice,motore}.rs` | ciò che il motore impara |
| `crates/disco/src/scaricati.rs` | file scaricati e installer |
| `crates/disco-azioni/src/{lib,controlli,sposta,cestino,ciclo}.rs` | le sole funzioni che toccano file dell'utente |
| `crates/assistente/src/agente_disco/{mod,config,registro,proposte,quando,processi}.rs` | dati e regole, senza interfaccia |
| `crates/assistente/src/moduli/{disco,pagina_disco}.rs` | carta e pagina, funzioni pure |
| `crates/assistente/src/ponte/con_disco.rs` | vita del modulo |
| `crates/assistente/ui/impianti/disco.slint` | dettaglio della proposta e stati |
| `crates/assistente/ui/impostazioni_disco.slint` | sezione delle Impostazioni, fuori dal file da 4.300 righe |

---

### Task 1: Protocollo 2 e ciò che il motore deve sapere

**Files:** Modify `disco-protocollo/src/lib.rs`, `disco/src/{perimetro,scorri,sistema,versioni,indice,motore,doppioni}.rs`, `disco/Cargo.toml` (feature `Win32_Storage_CloudFilters`).

**Interfaces — Produces:**
```rust
pub const VERSIONE: u32 = 2;
pub struct Richiesta { /* come prima */
    #[serde(default)] pub cloud: Vec<String>,          // segnate a mano
    #[serde(default)] pub parole_versione: Vec<String>, // vuoto = quelle di serie
    #[serde(default = "ore")] pub ore_recente: u32,     // di serie 24, minimo 1
}
pub enum Nuvola { No, Si, NonSiSa }                     // sostituisce `onedrive: bool`
pub struct VoceFile { pub percorso: String, pub byte: u64, pub modificato: i64, pub nuvola: Nuvola, pub impronta: Option<String> }
pub struct Esito { /* `esclusi_dai_tetti` diventa: */ pub doppioni_fuori: u64, pub versioni_fuori: u64, /* … */ }
Evento::Errore { codice: Codice, #[serde(default)] quale: Option<Quale> }
pub enum Quale { Radice(u32), Esclusa(u32), Cloud(u32), Sistema } // posizione nella richiesta, mai il percorso
pub enum Codice { /* + */ MotoreGiaAperto }
pub fn evento_da_riga(s: &str) -> Result<Evento, Codice>; pub fn riga_da_comando(c: &Comando) -> String; // O25
```

- [ ] **Prove rosse**, protocollo: `richiesta_della_versione_1_si_legge` (i tre campi mancano → vuoto, vuoto, 24); `evento_non_valido_non_cita_il_testo`; `debug_senza_percorsi` esteso a `Quale` e `Nuvola`.
- [ ] **Prove rosse**, motore:
  - `errore_dice_quale_cartella`: seconda esclusa inesistente → `RadiceRifiutata` con `Esclusa(1)` (O33).
  - `dati_come_le_radici` (O13): `dati` relativa, UNC, dentro una radice, giunzione → `DatiNonScrivibili`; `indice.jsonl` che è un collegamento fisico (due nomi) → idem, e l'altro nome resta invariato byte per byte.
  - `un_motore_per_volta` (O15): il secondo sulla stessa `dati` → `MotoreGiaAperto` (file di blocco aperto senza condivisione).
  - `indice_dimentica_gli_spariti` (O16): dopo un giro completo le voci sotto le radici non più viste non ci sono; dopo un giro fermato restano. Indice oltre 256 MB → si ricomincia da vuoto.
  - `solo_ntfs_e_refs` (O10): file system finto «FAT32»/«Google Drive» → radice rifiutata.
  - `nuvola_tre_stati` con interrogazione finta: sotto radice → `Si`; «non sotto una radice» → `No`; altro errore → `NonSiSa`; segnata a mano → `Si`.
  - `data_da_sola_non_e_versione` (D6): «elenco 2026-11-01/2026-12-01» → nessun gruppo; «elenco 2026-11-01» e «elenco 2026-11-01 (1)» → un gruppo.
  - `parole_di_versione_dalla_richiesta`: `["entwurf"]` riconosce «Plan entwurf» e non più «Piano bozza».
  - `ore_recente_minimo_uno`: 0 vale 1.
- [ ] Vederle fallire, implementare, vederle passare. I gruppi con impronta la portano in esadecimale (O21).
- [ ] `cargo test --workspace` e clippy verdi; commit `feat(disco): protocollo 2, cloud a tre stati, dati protetti (I2, Task 1)`.

### Task 2: Scaricati e installer

**Files:** Create `disco/src/scaricati.rs`; Modify `disco-protocollo/src/lib.rs`, `disco/src/{lib,motore}.rs`, `disco/Cargo.toml`.

**Interfaces — Produces:**
```rust
Richiesta { #[serde(default)] pub scaricati: Vec<String> }  // sottoinsieme delle radici: di serie Download
pub struct Scaricato { pub file: VoceFile, pub sito: Option<String>, pub installer: Option<Installer> }
pub struct Installer { pub nome: String, pub versione: String }
Esito { pub scaricati: Vec<Scaricato>, pub scaricati_fuori: u64 }  // al più 500, i più pesanti per primi
```
- `sito`: solo l'host di `HostUrl` da `Zone.Identifier`, mai l'indirizzo intero; lettura ≤ 4 KB.
- `installer`: `.exe` con `ProductName` e `ProductVersion` nelle risorse, `.msi` con le proprietà omonime. Il file **non si esegue mai**. Senza i due dati: `None`.
- Solo i file direttamente nella cartella, non nelle sottocartelle: una cartella scompattata non è «uno scaricato».

- [ ] **Prove rosse:** `sito_solo_host` (`https://a.example/x?token=1` → `a.example`); `zone_enorme_o_rotta` → `None`; `sottocartelle_no`; `file_da_100_byte_c_e` (la soglia dei doppioni non vale qui); `recenti_e_nuvola_segnati`; `tetto_500`; `exe_con_versione` su un exe della prova stessa; `exe_finto` → `None`.
- [ ] Implementare; `sorgente_in_sola_lettura` resta verde.
- [ ] Verifiche verdi; commit `feat(disco): scaricati e installer (I2, Task 2)`.

### Task 3: `disco-azioni`, il solo crate che tocca i file

**Files:** Create `crates/disco-azioni/`, `disco-protocollo/src/azioni.rs`; Modify `Cargo.toml`, `assistente/{Cargo.toml,src/main.rs}`.

**Interfaces — Produces:**
```rust
pub enum Ordine { Cestina(Lotto), Sposta { lotto: Lotto, dove: String }, Rimetti { voci: Vec<DaRimettere> } }
pub struct Lotto { pub file: Vec<Prova>, pub resta: Option<Prova>, pub perimetro: Richiesta }
pub struct Prova { pub percorso: String, pub byte: u64, pub modificato: i64, pub impronta: Option<String> }
pub struct DaRimettere { pub ora_in: String, pub era_in: String, pub byte: u64, pub impronta: String, pub nel_cestino: bool }
pub enum EventoAzione { Pronto { versione: u32 }, Comincio { indice: u32 }, Fatto { indice: u32, ora_in: String, impronta: String },
    Rifiutato { indice: u32, motivo: Motivo }, Finito }
pub enum Motivo { Cambiato, Sparito, FuoriPerimetro, NelCloud, InUso, SenzaCestino, EliminatoPerSempre, EsisteGia, AltroDisco, StessoFile, FlussiNascosti, NonRiuscito }
pub const ARGOMENTO: &str = "--azioni-disco";
trait Shell { fn cestina(&self, p: &Path) -> Result<PathBuf, Motivo>; fn rimetti(&self, da: &Path, a: &Path) -> Result<PathBuf, Motivo>; }
```
**Prima di ogni file**, nell'ordine: perimetro intero rifatto col codice di `disco` (O6), percorso risolto e identità sull'handle, 24 ore, cloud (`Si` e `NonSiSa` → `NelCloud`), dimensione e data, impronta **riletta** e mai presa dall'indice (O3). I quattro casi di O9 → `FuoriPerimetro`; un file con più nomi → `StessoFile`. Per i doppioni `resta` è obbligatorio: si apre senza condividere scrittura né eliminazione e resta aperto fino a fine lotto (O4); stessa identità → `StessoFile` (O5). Flussi oltre `Zone.Identifier` → `FlussiNascosti` (O8).

- [ ] **Prove rosse**, con `Shell` finta: una per `Motivo`; `doppione_senza_resta_rifiutato`; `chi_resta_cambia` (scrivere su `resta` a metà lotto fallisce); `chi_resta_sparito` → tutto il lotto rifiutato, nessun file mosso; `comincio_prima_di_toccare`; `un_rifiuto_non_ferma_gli_altri`; `stdin_chiuso_finisce_il_file_in_corso_e_si_ferma`.
- [ ] **Prove rosse**, spostare: `mai_sopra_un_altro` (contenuti intatti); `altro_volume` → `AltroDisco`; `cartella_di_arrivo_creata`; `arrivo_nel_cloud_rifiutato`; `rimetti_non_copre_un_file_nato_dopo`.
- [ ] **Prova rossa** `fuori_da_disco_azioni_nessuna_eliminazione`: nei sorgenti di `assistente/src/agente_disco` e `ponte/con_disco.rs` nessuna funzione che elimini, sposti o copi, tranne la scrittura atomica di `config.rs` e `registro.rs`.
- [ ] Implementare; `Shell` vera secondo D7, ripristino con `MoveItem` dal Cestino.
- [ ] Prova «GIRA» solo su GitHub Actions: un file temporaneo va nel Cestino e torna identico; uno su un volume senza Cestino resta al suo posto.
- [ ] `main.rs`: ramo `--azioni-disco` accanto a quello del motore, prova come `e_il_motore`.
- [ ] Verifiche verdi; commit `feat(disco): azioni in un processo a parte, sempre ricontrollate (I2, Task 3)`.

### Task 4: `disco.json`, protezioni sospese e registro

**Files:** Create `assistente/src/agente_disco/{mod,config,registro}.rs`; Modify `casa-core/src/config.rs` (`disco_configurato: bool`).

**Interfaces — Produces:**
```rust
pub struct ConfigDisco { pub versione: u32, pub guarda: Vec<String>, pub escluse: Vec<String>, pub cloud: Vec<String>,
    pub destinazioni: Vec<Destinazione>, pub categorie: Vec<Categoria>, pub copie: u8, pub soglie: Soglie, pub quando: Quando, #[serde(flatten)] pub extra: Extra }
pub struct Destinazione { pub id: String, pub nome: String, pub percorso: String, pub volume: String }
pub struct Categoria { pub id: String, pub nome: String, pub estensioni: Vec<String>, pub destinazione: Option<String>, pub sotto: String }
pub struct Soglie { pub doppioni_kb: u32 /*100*/, pub spazio_percento: u8 /*15*/ }
pub enum Lettura { MaiConfigurato, Pronta(ConfigDisco), Ferma(MotivoFermo) }
pub enum MotivoFermo { Manca, Illeggibile, VersioneNuova, Ridotta(Vec<Riduzione>) }
pub fn leggi(dati: &Path, configurato: bool) -> Lettura;  pub fn salva(dati: &Path, c: &ConfigDisco) -> io::Result<()>;
pub fn valida_destinazione(p: &str, c: &ConfigDisco, s: &dyn Sistema) -> Result<Destinazione, String>;
pub struct Azione { pub id: u64, pub quando: i64, pub genere: Genere, pub da: String, pub a: String, pub byte: u64, pub impronta: String, pub stato: StatoAzione }
pub enum StatoAzione { Cominciata, Fatta, Rifiutata(Motivo), Rimessa, NonSiSa }
```
- Tutto in `avvio::cartella_locale` (O14). Volume = GUID **e** numero di serie; se uno dei due cambia la destinazione è «mancante».
- `Riduzione`: esclusa tolta, segno cloud tolto, cartella da guardare aggiunta, destinazione nuova o cambiata, meno copie.
- Cartelle di serie da `SHGetKnownFolderPath`. Se si aggiunge la cartella utente intera si propongono come escluse `.ssh`, `.gnupg`, `.aws`, `.azure`, `.kube` che esistono (O12).
- Registro: una riga per cambio di stato, `sync_all` **prima** di ordinare e dopo l'esito; 12 mesi.

- [ ] **Prove rosse:** `manca_dopo_la_prima_accensione` → `Ferma(Manca)` e **nessun** file scritto; `illeggibile_non_si_riscrive`; `versione_futura`; una per `Riduzione`; `aggiungere_un_esclusa_da_fuori_non_ferma`; `campi_sconosciuti_conservati`; `scrittura_atomica`; `destinazione_rifiutata` (rete, altro tipo di unità, cloud, sistema, esclusa, con dentro una cartella guardata: ciascuna con la sua frase); `destinazione_dentro_una_guardata_ammessa`; `file_di_prova_sempre_tolto`; `volume_scambiato`; `registro_riga_a_meta` (riga tronca ignorata, le altre buone); `cominciata_senza_esito` → `NonSiSa`, poi verificata guardando dove sta il file; `dodici_mesi`.
- [ ] Implementare, verifiche verdi; commit `feat(disco): configurazione e registro (I2, Task 4)`.

### Task 5: Le proposte

**Files:** Create `assistente/src/agente_disco/proposte.rs`.

**Interfaces — Produces:**
```rust
pub enum Genere { Installer, Doppioni, Sposta, Versioni }
pub struct Proposta { pub chiave: String, pub genere: Genere, pub file: Vec<Prova>, pub tieni: Option<usize>, pub dove: Option<Arrivo>, pub byte: u64 }
pub enum Risposta { No, PiuTardi { fino: i64 } }
pub fn proposte(e: &Esito, c: &ConfigDisco, r: &Risposte, installati: &[Programma], ora: i64) -> Vec<Proposta>;
pub fn nome_a_schermo(p: &str) -> String;   // O22
pub fn quanto(byte: u64) -> String;         // «1,8 GB», «96 MB»
```
- `chiave` = genere + impronte (o byte e data) dei file: il «No» vale finché un file non cambia. «Più tardi» = 7 giorni.
- Ordine: spazio sotto soglia → prima chi libera; poi per byte. Al più 10; gli scaricati si raggruppano per categoria.
- `tieni` di serie: mai uno in Download o sul Desktop se ce n'è un altro; a parità il percorso più corto. Un file nel cloud resta sempre e non si può scegliere di toglierlo; se ne restano meno di due fuori dal cloud e nessuno da togliere, niente proposta.
- Nessuna proposta di spostare un file già sotto la sua destinazione, senza destinazione o su un altro volume.

- [ ] **Prove rosse:** `no_finche_non_cambia`; `piu_tardi_sette_giorni`; `installer_versione_uguale_o_piu_nuova` (3.10 > 3.9; versione non confrontabile → niente); `nome_simile_non_basta`; `tieni_di_serie`; `cloud_resta`; `cloud_non_si_sa_come_cloud`; `gia_a_posto`; `altro_volume`; `al_piu_dieci`; `nome_con_direzione` (`U+202E`, a capo, controlli spariscono a schermo, il percorso per agire no).
- [ ] Implementare, verifiche verdi; commit `feat(disco): proposte (I2, Task 5)`.

### Task 6: Avviare i processi, e quando

**Files:** Create `assistente/src/agente_disco/{processi,quando}.rs`; Modify `sistema/aggiorna.rs` (chi chiude prima di installare).

**Interfaces — Produces:**
```rust
pub trait Avviatore { fn avvia(&self, argomento: &str) -> io::Result<Box<dyn Figlio>>; }  // finto nelle prove
pub struct Giro { /* … */ } impl Giro { pub fn pausa(&self); pub fn riprendi(&self); pub fn ferma(&self); pub fn chiudi(self, entro: Duration) -> bool; }
pub enum NovitaGiro { Avanzamento { file: u64, byte: u64 }, Esito(Esito), Rifiutato { codice: Codice, quale: Option<Quale> }, Interrotto }
pub enum Mossa { Niente { fino: Duration }, Avvia(TipoGiro), Pausa, Riprendi }
pub fn mossa(s: &Situazione, ora: i64) -> Mossa;           // pura: D11, frequenze di §5
```
- Argomento per primo, `CREATE_NO_WINDOW` (O23); stdout letto sempre, senza tetto di riga del comando (O24); `versione` diversa da `VERSIONE` → `Interrotto` (O26); dopo l'`Esito` si aspetta che esca (O27); prima di un aggiornamento si chiude e si aspetta, e mentre un'azione è in corso l'aggiornamento aspetta (O28).

- [ ] **Prove rosse** su `mossa`: una per condizione di D11; `controlla_ora_ignora_inattivita_e_corrente_non_la_ram`; `torna_al_pc_pausa`; `giro_saltato_una_volta_sola`; `orologio_indietro`. Su `processi` con un figlio finto: versione diversa; morte a metà; esito da 3 MB; `chiudi` entro il limite. Un giro vero su cartella temporanea con l'eseguibile di prova, come `disco/tests/processo.rs`.
- [ ] Implementare, verifiche verdi; commit `feat(disco): avvio dei processi e orari (I2, Task 6)`.

### Task 7: Modulo, carta, ponte e avvisi

**Files:** Create `moduli/disco.rs`, `ponte/con_disco.rs`; Modify `moduli/{mod,modulo}.rs`, `avvisi.rs`, `attenzione.rs`, `ponte.rs`, `ponte/{con_moduli,con_avvisi,con_benvenuto,con_ricerca}.rs`, `pannello.rs`, `pillola.rs`, `main.rs`.

**Interfaces — Produces:** `DISCO: Identita { id: "disco", nome: "Disco", nome_breve: "Disco", icona: "disco", pagina: true }`, in fondo a `disponibili()`; `acceso_di_serie(id) -> bool` (falso solo per `disco`), usata da `attivo`; `Ponte::{avvia_disco, disco_risposta(&str, Sì|No|PiùTardi), disco_controlla_ora, disco_rimetti(u64)}`; `TipoAvviso::{DiscoProposte, DiscoSpazio}`, id `disco-proposte`, `disco-spazio`.
- Carta: «4 proposte» + «92 GB liberi»; senza proposte «92 GB» + «Tutto in ordine»; sotto soglia tono Guarda + «Spazio quasi finito»; fermo: «Fermo» + «Serve una tua scelta».
- Proposte: solo Coda, un riepilogo per giro. Spazio: pillola e Windows, 20 s, al più una volta al giorno. Mai nomi di file nelle notifiche.
- «Nessun doppione» solo con `negati` e `cambiati` a zero (O17); se no «N file non si sono potuti leggere».
- Un solo lavoro alla volta: durante un'azione niente giro, e viceversa.

- [ ] **Prove rosse:** `disco_spento_di_serie` e, spento, nessun processo e nessuna lettura; `nove_moduli_due_pagine` (F6 col modulo vero); `spegnerlo_ferma_il_giro`; `si_una_volta_sola` (due risposte alla stessa chiave → un ordine); `esclusa_mancante_ferma_e_nomina`; `esito_dopo_lo_spegnimento_si_butta`; `riepilogo_una_voce_per_giro`; `spazio_una_volta_al_giorno`; `notifica_senza_nomi`.
- [ ] Aggiornare solo i test che contano i moduli, dicendo quali nel rapporto.
- [ ] Verifiche verdi; commit `feat(disco): modulo, carta e avvisi (I2, Task 7)`.

### Task 8: La pagina Disco

**Files:** Create `moduli/pagina_disco.rs`, `ui/impianti/disco.slint`; Modify `ui/{voci,pannello}.slint`, `ponte/con_disco.rs`, `test_ui.rs`.

Aspetto e testi dalla bozza, sezioni 1A, 2 e 3, senza ciò che ha il segno «arriva dopo». Elenco da 330, dettaglio da 346, corpo 224; oltre 4 righe l'elenco scorre.
- Testata: «4 proposte · 92 GB liberi · Analizza e proponi», filtri «Proposte» e «Fatto», «Controlla ora».
- Dettaglio: `Sì, sposta` / `Sì, nel Cestino` / `Sì, tieni questa` · `No` · `Più tardi`; `Vedi i file`; `Cambia` per la destinazione di quella volta. Versioni: `Apri la cartella` · `Va bene così` · `Più tardi`.
- Il Sì al Cestino apre la conferma nel dettaglio, fuoco su «Annulla», pulsante rosa «Metti nel Cestino».
- Stati: prima accensione, in corso (Pausa, Ferma), niente da proporre, fermo (una frase per ogni `MotivoFermo` e per l'esclusa mancante, con le sue due scelte).
- Un permesso di Claude passa sopra e la pagina si sospende.

- [ ] **Prove rosse** (UI senza finestre): `un_solo_bianco` in ogni stato; `doppio_clic_su_si` → una risposta, e la proposta che prende il posto non riceve il secondo clic; `invio_ripetuto`; `conferma_fuoco_su_annulla`; `esc_chiude_solo_la_conferma`; `tastiera_giro_intero`; `narratore_dice_cosa_e_dove`; `cloud_non_sceglibile`; `nome_di_200_caratteri` senza sovrapposizioni a scala 1 e 1,75; `permesso_sopra`; `rimetti_a_posto_non_riuscito` dice perché.
- [ ] Immagini di ogni stato in `W/immagini/`, confrontate con la bozza dal revisore.
- [ ] Verifiche verdi; commit `feat(disco): pagina Disco (I2, Task 8)`.

### Task 9: Impostazioni › Disco

**Files:** Create `ui/impostazioni_disco.slint`; Modify `ui/impostazioni.slint`, `finestra_impostazioni.rs`, `ponte/con_disco.rs`, `sistema/scegli_file.rs` (`scegli_cartella`, `FOS_PICKFOLDERS`).

Dalla bozza, sezione 4: pagina con riassunti e «›» per Cartelle da guardare, Cartelle escluse, Cartelle nel cloud, Destinazioni, Categorie, Quando lavorare, Soglie. La sezione c'è solo a modulo acceso.
- Una cartella guardata dentro un'esclusa si mostra come «Non si legge: è dentro «X»».
- Togliere un'esclusa o un segno «nel cloud» chiede conferma. Togliere una destinazione svuota le categorie che la usano e lo dice. Nessuna di queste sposta file.
- Ogni cambiamento vale dal giro dopo; quello in corso, se tocca le cartelle, si ferma.

- [ ] **Prove rosse:** `aggiungi_e_togli` per ognuno dei cinque elenchi; `destinazione_rifiutata_dice_perche`; `togli_esclusa_chiede`; `cambio_ferma_il_giro`; `non_salvata_lo_dice` (disco pieno finto: a schermo resta com'era); `sezione_assente_da_spento`; `tastiera_e_narratore`.
- [ ] Immagini, verifiche verdi; commit `feat(disco): impostazioni (I2, Task 9)`.

### Task 10: Chiusura

**Files:** Modify `CHANGELOG.md`, `docs/superpowers/test-finale-isola.md`, questo piano (sezione «Dopo I2»).

- [ ] Prova d'insieme su cartella temporanea con i due processi veri: giro → tre proposte → sì a spostamento → «Rimetti a posto» → contenuti identici all'inizio.
- [ ] Misure con `tools\misura.ps1`, 2 corse per versione: isola a riposo col modulo spento e acceso (+0,2 MB e 0,05 % CPU rispetto a I1); pannello aperto sulla pagina; motore ≤ 150 MB con scaricati e impronte.
- [ ] Tabella O1–O35: fatto in quale task, o perché no.
- [ ] Test finale: voci per Paolo (cartella di prova, poi Download vero; OneDrive vero), «Da decidere» con D3, D6, D9.
- [ ] Verifiche verdi; commit `docs: chiusura di I2 (Task 10)`.

## Dopo I2
I3 comincia da qui. Le decisioni che aspettano Paolo sono in `test-finale-isola.md`, sezione «I2».

### Obblighi O1–O35 di I1
Controllati nel codice il 31/12/2026: accanto a ognuno il task di I2 che l'ha chiuso e la prova col nome di oggi. Le prove segnate (GIRA) sul PC di sviluppo si saltano: girano solo su GitHub Actions, quindi dopo il push.

| # | Obbligo, in breve | Esito | Task | Prova, o perché no |
|---|---|---|---|---|
| O1 | Librerie sincronizzate fuori da `%OneDrive%` | Fatto, non visto dal vero | 1 | `solo_un_errore_vuol_dire_non_sincronizzata`; `radice_sincronizzata_vera` (GIRA): su GitHub Actions fallisce se la radice di prova non si registra (R23). Mai provato con una libreria di SharePoint vera |
| O2 | Cloud a tre stati; «non si sa» come cloud | Fatto | 1, 3, 5 | `nuvola_tre_stati`, `cloud_non_si_sa_come_cloud`, `nel_cloud`. Un servizio che Windows non riconosce risulta «no» finché non si segna a mano |
| O3 | Ricalcolare l'impronta di tutte le copie, senza indice | Fatto | 3 | `cambiato`, `chi_resta_cambia` |
| O4 | Dal ricalcolo al Cestino senza buchi | Fatto; col Cestino vero solo su GitHub | 3 | `chi_resta_toccato_a_meta_lotto`, `scritto_prima_della_shell`, `scambiato_prima_della_shell`; `nel_cestino_e_ritorno_identico` (GIRA) |
| O5 | Due copie che sono lo stesso file | Fatto | 3 | `stesso_file` in `disco-azioni` |
| O6 | Rifare tutto il perimetro al momento dell'azione | Fatto | 3 | `fuori_perimetro`, `cartelle_dove_non_si_agisce`, `nel_cloud`, `recente` |
| O7 | Vale anche per le versioni | Non serve in I2 | 5, 8 | Le versioni si mostrano soltanto: `Genere::Versioni` ha «Apri la cartella», «Va bene così» e «Più tardi». Da riaprire se un giorno si potranno eliminare |
| O8 | Flussi, permessi, cifratura, date | In parte | 3 | Flussi: `flussi_di_un_file`, `flussi_nascosti`, con un flusso diverso da `Zone.Identifier` il file non si tocca. Permessi, cifratura EFS e date delle due copie non si confrontano e non si dicono |
| O9 | I quattro casi accettati in lettura | Fatto | 3 | Repository bare e `AppData` altrui: `cartelle_dove_non_si_agisce`, `appdata_degli_altri`. Collegamenti fisici: `stesso_file`, per doppioni, installer e spostamenti. Dischi montati in una cartella: `fuori_perimetro` |
| O10 | Solo NTFS e ReFS | Fatto | 1 | `solo_ntfs_e_refs` |
| O11 | Date nel nome | Fatto, da confermare (D6) | 1 | `data_da_sola_non_e_versione` |
| O12 | Cartelle delicate escluse di serie | Fatto | 4, 9 | `cartelle_delicate_consigliate`, `prima_accensione` |
| O13 | `dati` coi controlli delle radici | Fatto | 1 | `dati_come_le_radici`, `indice_con_due_nomi`, `mai_attraverso_un_collegamento` |
| O14 | `dati` nella cartella locale, mai sincronizzata | Fatto | 4 | `dati_mai_nel_cloud_ne_in_rete` |
| O15 | Un motore per volta | Fatto | 1 | `un_motore_per_volta` |
| O16 | Pulizia e limite dell'indice | Fatto | 1 | `indice_dimentica_gli_spariti`, `indice_smisurato_si_ricomincia` |
| O17 | «Nessun doppione» solo se si è letto tutto | Fatto | 7 | `nessun_doppione_solo_se_letto_tutto` |
| O18 | Dopo `Ferma`: consegnare ogni gruppo appena pronto | Rinviato a I3 (R51) | — | Perché: cambia il protocollo fra motore e isola, e non mette file a rischio. Effetto: se il lavoro non si ferma entro 1,5 secondi i doppioni di quel giro mancano, e l'esito prende il posto di quello di prima (`con_disco.rs`, `finito`), quindi spariscono anche le proposte di doppioni già viste, fino al giro dopo. A schermo si dice che il controllo non è arrivato in fondo. Le impronte già calcolate restano, e il giro dopo fa prima: `interrotto_conserva_le_impronte` |
| O19 | Il più recente può non essere l'ultimo | Fatto | 10 | La pagina scrive «Contenuto diverso: decidi tu. Escluse le ultime 24 ore.»: `versioni_senza_le_recenti` |
| O20 | Due conti per ciò che resta fuori | Fatto | 1 | `doppioni_oltre_tutti_e_due_i_tetti` |
| O21 | Impronta nell'esito | Fatto | 1, 5 | `gruppi_con_l_impronta`, `no_finche_non_cambia` |
| O22 | Nomi ripuliti a schermo | Fatto | 5, 8 | `nome_con_direzione`, `nessun_carattere_che_inganna` |
| O23 | Senza finestra, argomento per primo | Fatto | 6 | `argomento_per_primo_e_da_solo`; `CREATE_NO_WINDOW` in `agente_disco/processi.rs`, senza una prova sua |
| O24 | Leggere sempre lo stdout, eventi oltre 1 MiB | Fatto | 1, 6 | `evento_oltre_un_mega`, `esito_da_3_mb_dopo_l_uscita` |
| O25 | Errori senza percorsi | Fatto | 1 | `evento_non_valido_non_cita_il_testo` |
| O26 | Controllare la versione | Fatto | 1, 6 | `versione_diversa_interrotto`, `versione_diversa_niente_ordine`, `richiesta_della_versione_1_si_legge` |
| O27 | Aspettare che il motore riordini l'indice | Fatto | 6 | `tempo_per_finire_la_pulizia`, `chi_non_esce_si_termina` |
| O28 | Prima di installare, chiudere il motore | Fatto | 6, 7 | `installa_aspetta_disco`, `il_turno_chiude_tutto_ma_non_termina_le_azioni` |
| O29 | Il motore non apre tubi | Fatto | 10 | Vietati nel sorgente del motore, del protocollo e della parte di isola dell'agente disco: `sorgente_in_sola_lettura`, `il_controllo_vede_rete_e_programmi`. Il divieto guarda i nomi delle funzioni: un tubo aperto per percorso, come un file, non lo vedrebbe |
| O30 | Un ciclo suo per le azioni | Fatto | 3 | `un_ordine_poi_esce`, `azioni_prima_dell_istanza` |
| O31 | `Pausa` appena torna la persona | Fatto; l'oplock no | 6, 7 | `torna_al_pc_pausa`, `pausa_a_meta_del_file`. L'oplock resta un'idea per dopo |
| O32 | In pausa una cartella può restare aperta | Fatto | 10 | In pausa l'elenco si chiude, e poi la cartella si ricontrolla e si rilegge da capo: `in_pausa_la_cartella_si_lascia`, `dopo_la_pausa_si_ricontrolla`, `pause_frequenti_su_una_cartella_grande` |
| O33 | Dire quale cartella fa rifiutare | Fatto, tranne un caso | 1, 7 | `errore_dice_quale_cartella`, `esclusa_mancante_ferma_e_nomina`, `cartella_rifiutata_toglie_le_proposte`. Un `APPDATA` su un percorso di rete non ha una prova |
| O34 | Dire quanto dura | In parte | 8 | La pagina conta i file guardati e mostra una barra rispetto all'ultimo controllo (`avanzamento_non_rifa_la_pagina`); non dice i minuti. Tempi misurati nel CHANGELOG, «I2, chiusura: misure» |
| O35 | `misura.ps1` somma tutto l'albero | Tenuto presente | 10 | Le corse di I2 valgono solo con un processo in tutta la misura; lo script comune non è cambiato |

Dei paragrafi generici prima dell'elenco: tutto viene dalla configurazione, senza valori personali di serie (`richiesta_dalla_configurazione`, `di_serie_senza_destinazioni`); un'esclusa che manca ferma e si dice (`esclusa_mancante_ferma_e_nomina`); una radice dentro un'esclusa si vede (`guardata_dentro_un_esclusa`); `disco.json` illeggibile ferma il modulo (`illeggibile_non_si_riscrive`). Dei tre campi nuovi le cartelle nel cloud si impostano; **le parole di versione e le ore «recenti» il motore le accetta (`parole_di_versione_dalla_richiesta`, `ore_recente_minimo_uno`), ma isola manda sempre quelle di serie: non c'è un'impostazione.**

### Scarto dalla spec §6
«I doppioni fra il PC e una destinazione sono normali […] e non generano proposte»: il codice invece li propone, se la destinazione sta dentro una cartella guardata (`doppioni` in `agente_disco/proposte.rs` non guarda le destinazioni). Lo ha trovato la revisione finale (M4). Nessun file è a rischio: servono due sì, si passa dal Cestino e una copia resta. Si decide prima di I3, quando le copie in una destinazione conteranno per A13 (R54; «Da decidere», 13, nel test finale).

### Per I3
**Si comincia da qui**, rilievi della revisione finale rinviati (R53). Nessuno mette file a rischio.
1. **M3**: `scrivi_atomico` di `casa-core` prova la rinomina una volta sola. Se in quell'istante un antivirus tiene il file, l'avviso dello spazio slitta di un'ora. Riprovare per qualche decimo di secondo, come `leggi_riprovando`. Non era la causa delle cadute di `spazio_una_volta_al_giorno`: lì due thread dei lavori scrivevano insieme, e riprovare non sarebbe bastato (corretto in `58685e0`).
2. **M6**: il divieto di rete, tubi e altri programmi non copre `disco-azioni/src`. Applicare l'elenco `MAI`, con le eccezioni necessarie.
3. **Una cartella esclusa rinominata a giro in corso**, dentro una guardata, si legge fino a fine giro (`perimetro.rs`). Va chiuso prima che Claude riceva dei nomi.
4. **`riavvia` in `aggiorna.rs`**: se Windows non avvia l'eseguibile entro circa 2 secondi isola resta chiusa. Insistere più a lungo, per esempio 30 secondi.
5. **m12**: `servizi.rs` passa sempre `Some` per lo schermo intero, quindi una lettura non riuscita vale «no» invece di «non si sa».
6. **M6 del Cestino**: `uno_solo` (`con_disco.rs`) aspetta senza limite il lavoro di prima. Se quello è fermo in una lettura del disco che non torna, la carta resta su «Leggo» e Impostazioni › Disco non risponde fino alla riapertura. Dire almeno nella carta che si aspetta.
7. **M7 del Cestino**: l'avviso dello spazio si può perdere. Se Disco si spegne subito dopo che la storia è salvata, l'avviso risulta dato e torna solo il giorno dopo; la carta però mostra lo spazio appena si riaccende.

Poi: O8 (permessi, cifratura, date), O18 (consegnare i gruppi appena pronti e, di un giro fermato, non buttare le proposte di prima), i minuti di O34, le impostazioni per parole di versione e ore, l'oplock di O31.
