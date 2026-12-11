# G0 · Panoramica da 5 a 8 moduli + G1 · interfaccia comune e Musica — piano di realizzazione

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** far spazio al quinto e al sesto modulo nella Panoramica (G0, regole già decise nel ridisegno) e aggiungere il primo modulo nuovo, la **Musica** (G1): ciò che suona in qualsiasi app su Windows, con copertina e avanzamento, avvia/pausa e volume del PC, sopra un'interfaccia comune dei moduli.

**Architecture:** come nelle fette F1–F5, le decisioni sono funzioni pure in Rust e Slint disegna. G0 sostituisce l'array fisso `MODULI` con l'elenco dei moduli disponibili sul sistema, porta la Panoramica da 4 a 8 posti fissi (Griglia a due righe, Orologio con i compatti nella fascia) e fa seguire all'arbitro della pillola l'ordine dell'utente. G1 introduce `trait Modulo`, il modulo puro `moduli::musica`, il servizio Windows `sistema::media` (thread `media` sugli eventi del servizio media di Windows, nessun sondaggio) e il cablaggio nel ponte, nella carta e nella pillola.

**Tech Stack:** Rust 2021, Slint `=1.18.1` (Skia software), crate `windows` 0.62.2 (già presente; feature nuove `Media_Control`, `Storage_Streams`, `Graphics_Imaging`), windows-sys 0.52, casa-core (configurazione).

**Spec:** `docs/superpowers/specs/2026-12-11-assistente-focus-musica-design.md` (§5 Musica, §6 interfaccia comune, §9 leggerezza) e, per G0, `docs/superpowers/specs/2026-11-20-assistente-ridisegno-design.md` §5.5 (Griglia e Orologio da 5 a 8 moduli), §5.9 (tastiera e Narrator), §5.10 (contratto), §8 (fetta F6).

## Decisioni di Paolo (11/12/2026)

1. Musica: **avvia/pausa e volume del PC** (non il volume della sola app); niente brano precedente/successivo né salto.
2. Pillola: **regola di oggi**, niente isola divisa; l'arbitro segue **l'ordine dell'utente**; ordine predefinito **Agenti → Focus → Musica** → Casa → PC → Collegamenti (Focus arriva in G2: fino ad allora Agenti → Musica → Casa…).
3. Musica **solo su Windows**: altrove il modulo non esiste.
4. **G0 prima di G1** (11/12): la Panoramica ha 4 posti (`moduli::panoramica::POSTI`), la Musica è il quinto modulo.

## Decisioni del coordinatore (da confermare a Paolo nel messaggio finale)

- **D1 · In G0 niente prestito di tessera** (ridisegno §5.5, Orologio): con la Griglia predefinita e al più 6 moduli serve poco; resta in F6. *Costo se sbagliata*: un task in più.
- **D2 · «Tutte le app» dell'Orologio** mostra la Panoramica in Griglia finché il pannello resta aperto o si sceglie la scheda Panoramica; nessuna vista nuova. *Costo*: una vista apposta.
- **D3 · Il valore di un compatto è la parola del tono** (`Tono::parola`, ≤ 8 caratteri): oggi il contratto non ha un valore breve per modulo. *Costo*: un campo in `Riassunto` e una funzione per modulo.
- **D4 · Interruttori in Impostazioni › Isola, gruppo «MODULI», solo per i moduli nuovi** (Musica in G1, Focus in G2). Agenti, Casa, PC e Collegamenti restano sempre accesi: spegnere Agenti spegnerebbe i permessi di Claude, e la loro gestione è di F6. *Costo*: quattro righe in più.
- **D5 · Tempi**: l'attività della Musica sparisce dalla pillola **5 s** dopo la pausa (`PAUSA_SPARISCE`); la carta torna «Niente in riproduzione» dopo **10 min** senza nulla che suona (`DIMENTICA_DOPO`); avanzamento nella pillola ridisegnato al più ogni **2 s** (`PASSO_AVANZAMENTO`) e nella carta al più ogni **5 s**, solo se visibili. *Costo*: tre costanti.
- **D6 · Copertina** decodificata e ridotta a **64 × 64** con il decodificatore di Windows (`Windows.Graphics.Imaging.BitmapDecoder` + `BitmapTransform`), niente crate d'immagini nuovi (`image` ha solo PNG); tenuta in memoria, mai su disco.
- **D7 · Clic sul corpo della carta Musica**: porta in primo piano l'app che suona. Con un id `nome.exe` o senza «!»: la prima finestra visibile di primo livello del processo con quel nome; con un AUMID (contiene «!»): `shell:AppsFolder\<AUMID>` con `ShellExecuteW`. Se nulla corrisponde, non succede niente e il pannello resta aperto.
- **D8 · Nome dell'app** dall'id di Windows con una funzione pura: toglie «.exe» e la parte dopo «!»; tabella nota `msedge→Edge`, `chrome→Chrome`, `firefox→Firefox`, `spotify→Spotify`, `vlc→VLC`; altrimenti iniziale maiuscola. Mai `AppInfo` (non serve una seconda chiamata WinRT).
- **D9 · Nessuna prova dal vivo a fine G0** (con 4 moduli non cambia nulla di visibile); G0 e G1 si provano dal vivo insieme a fine G1, poi push con l'ok di Paolo.

## Global Constraints

- Lingua: tutto in italiano (codice, commenti, testi, commit). Commit con `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>` e `Claude-Session: https://claude.ai/code/session_014N636dHJ76TC3wfVzHzbiN`.
- Compilare solo da PowerShell, con `$env:CARGO_TARGET_DIR='C:\Work\Sviluppo\itsyhome-windows\target\agente'` (implementatori) o `target\revisore` (revisori), **una sola target condivisa** fra gli agenti; suite in primo piano; sorgenti solo con gli strumenti Edit/Write. Rust 1.94 in locale e 1.100 in CI.
- **Prima la documentazione, poi il codice** (§3 della spec): ogni modulo che chiama API di Windows cita in testa le pagine di learn.microsoft.com lette, con la data, come `sistema::non_disturbare` e `sistema::volume`.
- Contratto della carta (ridisegno §5.10, codice `moduli::controlla`): titolo e riga misurati in pixel coi caratteri incorporati; **niente testi a cronometro e niente `Timer` nelle carte** (`carte_senza_ridisegno_al_secondo` resta e si estende alla Musica); assenza ≠ zero («—» col motivo).
- Pillola (ridisegno §5.8, F4): precedenza bloccante → attenzione nuova → fatto → attività del primo modulo **nell'ordine dell'utente** (a parità la più recente) → riposo; Non disturbare: passa solo il bloccante. Le regole dei permessi M3 sono **intoccabili**: nessun test dei permessi si cambia o si toglie.
- Griglia (ridisegno §5.5): carte **182 × 108 r 20, spazio 8, 4 per riga**; fino a 4 moduli orologio grande + una riga; **da 5 a 8 due righe, l'ora va piccola in testata**; la voce che ti aspetta con 5+ moduli **copre la prima riga** (alta 108), nessuna carta si sposta, la carta coperta dice «Aspetta». Posizioni indipendenti dallo stato; ordine fermo a pannello aperto.
- Orologio (ridisegno §5.5): **4 tessere 182 × 84** dei primi 4 moduli fissati; oltre 4 moduli la fascia ospita i **compatti** degli altri che hanno qualcosa da dire (tono sopra Calmo), a **3 posti fissi** (nome breve ≤ 8 + valore ≤ 8), «+N» contato e «Tutte le app».
- Tastiera e Narrator (ridisegno §5.9): pool **fisso** di bersagli di fuoco (mai dentro `if`/`for`), ordine di Tab da funzione pura (`ordine_tab`), nomi per Narrator composti in Rust («Musica, Bohemian Rhapsody, modulo 2 di 5, azione: Pausa»).
- Leggerezza (spec §9): nessun timer continuo; il thread `media` aspetta gli eventi di Windows; proprietà Slint scritte solo quando cambiano. **Soglie a riposo** (Musica attiva, nulla che suona, pannello chiuso): RAM privata ≤ partenza + 0,2 MB **oltre al thread `media`** (il suo costo si misura e si riporta a Paolo a parte, come fu per «Non disturbare»), CPU ≤ 0,05 %; partenza = exe di `41658fa` rimisurata nello stesso giro a schermo sbloccato.
- Colori solo come token di `ui/tema.slint`; icone nuove da Lucide (`assets/icone/lucide/`: `music`, `play`, `pause`), SVG su griglia 24; testo ≥ 12 px; bersagli ≥ 32 px; stato = colore + forma + parola.
- Codice solo-Windows dietro `#[cfg(windows)]`, nessun codice morto su Linux/macOS; CI verde sui tre sistemi.
- Prove desktop: input solo con `PostMessage`/UIA al **proprio** PID, istanza di prova con `ITSYHOME_ASSISTENTE_DIR` su una cartella finta; mai sull'isola vera di Paolo; **mai avviare o fermare la musica vera di Paolo** senza il suo sì; processi fermati per PID dopo aver controllato il percorso. Mai l'Home Assistant vero nei test.
- Ogni task aggiorna `CHANGELOG.md` (Unreleased v3, «G0, Task N: …» / «G1, Task N: …») nel proprio commit; `cargo test --workspace` e `cargo clippy --workspace --all-targets -- -D warnings` verdi.
- Ramo `v3-assistente`, BASE `7cf4574`; commit locali sì, push/tag/merge no.

## Review Focus

1. **Configurazione salvata di prima** (4 moduli, chiave `claude`, id sconosciuti, Musica spenta): l'ordine dell'utente resta, la Musica entra subito dopo Agenti, un modulo spento non compare in dock, Panoramica, ricerca né pillola. → test in G0 Task 1 (`modulo_nuovo_entra_dopo_il_precedente`) e G1 Task 1 (`modulo_spento_assente_ovunque`).
2. **Permesso bloccante con 5–8 moduli**: copre la prima riga, nessuna carta si sposta, Tab parte da «Nega», la carta coperta dice «Aspetta» e torna alla risposta. → test in G0 Task 2 (`voce_copre_la_prima_riga`, `tab_con_otto_moduli`).
3. **Sessione che sparisce o cambia mentre è mostrata** (chiudi Spotify, il browser cambia scheda): pillola a riposo o sul nuovo brano, carta «Niente in riproduzione», nessun panico, nessuna copertina vecchia sul brano nuovo. → test in G1 Task 2 (`sessione_assente_niente_in_riproduzione`) e G1 Task 4 (`copertina_vecchia_non_resta`).
4. **Testi strani**: titolo vuoto, artista vuoto (radio web), titoli lunghissimi o con emoji: «Brano senza titolo», riga senza « · » vuoto, tutto accorciato con «…» entro la carta e nei 24 caratteri della pillola. → test in G1 Task 2 (`titoli_strani`).
5. **Comandi a vuoto o ripetuti**: avvia/pausa con la sessione appena sparita, doppio clic rapido sulla copertina, Musica spenta mentre suona: nessun errore mostrato, un comando per clic, thread fermo e attività tolta. → test in G1 Task 4 (`comando_senza_sessione_ignorato`, `spegnere_la_musica_ferma_il_thread`).

---

## G0 · Panoramica da 5 a 8 moduli

### Task G0.1: i moduli come elenco e l'arbitro sull'ordine dell'utente

**Files:**
- Modify: `crates/assistente/src/moduli/mod.rs:112-118` (`MODULI` → elenco), `crates/assistente/src/moduli/registro.rs` (`nuovo`, ordine), `crates/assistente/src/arbitro.rs:93-140` (passo 4), `crates/assistente/src/ponte.rs:1468-1480` (`scegli_pillola`), `crates/assistente/src/ricerca.rs:117`, `crates/assistente/src/moduli/collegamenti.rs:169`
- Test: `mod test` di `moduli/registro.rs` e `arbitro.rs`

**Interfaces:**
- Produces:
  ```rust
  // moduli/mod.rs
  pub const AGENTI: Identita; pub const CASA: Identita; pub const PC: Identita; pub const COLLEGAMENTI: Identita;
  /// I moduli che esistono su questo sistema, nell'ordine predefinito.
  pub fn disponibili() -> &'static [&'static Identita];
  /// Solo nei test: 8 moduli finti «prova1»…«prova8» (nome «Prova 1»…, icona «pc»).
  #[cfg(test)] pub fn prove(n: usize) -> Vec<&'static Identita>;
  // moduli/registro.rs
  impl Registro {
      pub fn nuovo(config: &[ConfigModulo]) -> Registro;                         // = con_moduli(config, disponibili())
      pub fn con_moduli(config: &[ConfigModulo], moduli: &[&'static Identita]) -> Registro;
      pub fn identita(&self, id: &str) -> Option<&'static Identita>;
      pub fn ordine_id(&self) -> Vec<&'static str>;
  }
  // arbitro.rs
  pub fn scegli(&mut self, attese: &Attese, attivita: &[Attivita], fatti: &[Fatto],
                ordine: &[&'static str], non_disturbare: bool, ora: Instant) -> Mostra;
  ```

- [ ] **Step 1: test che falliscono**
  - `registro::test::modulo_nuovo_entra_dopo_il_precedente`: con `disponibili = [agenti, prova1, casa, pc, collegamenti]` e config salvata `[collegamenti, claude, casa, pc]` l'ordine è `[collegamenti, agenti, prova1, casa, pc]` (il modulo che manca va subito dopo il suo precedente nell'ordine predefinito; se il precedente manca anch'esso, dopo il precedente ancora; in testa se nessuno c'è).
  - `registro::test::otto_moduli_di_prova`: `Registro::con_moduli(&[], &prove(8))` ha 8 schede in `moduli_ui()` e `nome_narrator(7)` finisce con «modulo 8 di 8».
  - `arbitro::test::attivita_nell_ordine_dell_utente`: due attività «agenti» (più recente) e «prova1»; con `ordine = [prova1, agenti]` vince «prova1»; con `[agenti, prova1]` vince «agenti»; un modulo fuori dall'ordine perde contro tutti.
- [ ] **Step 2: eseguirli e vederli fallire** — `cargo test -p assistente registro::test::modulo_nuovo arbitro::test::attivita_nell` → FAIL (funzioni assenti).
- [ ] **Step 3: implementare** `disponibili`, `prove`, `Registro::con_moduli`, `identita`, `ordine_id` e il nuovo parametro `ordine` di `scegli` (il passo 4 usa la posizione in `ordine`, fuori = in fondo). Tutti gli usi di `MODULI` passano a `disponibili()` o al registro; `ponte::scegli_pillola` passa `self.registro.borrow().ordine_id()`. Le chiamate di `scegli` nei test esistenti ricevono `&["agenti"]` (o l'ordine che il test intende), senza cambiarne le asserzioni.
- [ ] **Step 4: tutta la suite verde** — `cargo test --workspace` e clippy → PASS.
- [ ] **Step 5: CHANGELOG («G0, Task 1») e commit** `feat(moduli): elenco dei moduli disponibili e arbitro sull'ordine dell'utente (G0.1)`.

### Task G0.2: Griglia da 5 a 8 moduli

**Files:**
- Modify: `crates/assistente/src/moduli/panoramica.rs` (`POSTI` 4 → 8, `ordine_tab`, `Composizione`), `crates/assistente/ui/guscio/panoramica.slint` (posti `p4`…`p7`, due righe, voce sulla prima riga), `crates/assistente/ui/pannello.slint` (ora piccola nella riga alta con 5+ carte), `crates/assistente/src/ponte/con_moduli.rs` (carta coperta)
- Test: `mod test` di `moduli/panoramica.rs`; `crates/assistente/src/test_ui.rs`

**Interfaces:**
- Consumes: `Registro::con_moduli`, `prove(n)` (G0.1).
- Produces: `pub const POSTI: usize = 8;` `pub fn righe(moduli: usize) -> usize` (1 fino a 4, poi 2); `pub fn coperta(k: usize, moduli: usize, voce: bool) -> bool` (vera per k < 4 con 5+ moduli e voce mostrata). In Slint: `Panoramica.righe: int`, la carta coperta riceve `parola: "Aspetta"` da Rust.

- [ ] **Step 1: test che falliscono**
  - `panoramica::test::righe_per_moduli`: `righe(1..=4) == 1`, `righe(5..=8) == 2`.
  - `panoramica::test::tab_con_otto_moduli`: con voce, 8 carte di cui 3 con azione, ordine = Nega, Consenti, carte 0…7 (corpo e azione dove c'è), schede, ricerca, volume, menu; le carte coperte (0–3) **non** sono tappe finché la voce è mostrata.
  - `test_ui::griglia_cinque_moduli_due_righe`: 5 moduli di prova in Griglia → carte 0–3 alla stessa y, carta 4 una riga sotto (y + 116), x della carta 4 = x della carta 0; l'orologio grande non è visibile e l'ora è nella riga alta.
  - `test_ui::voce_copre_la_prima_riga`: 6 moduli e un permesso in attesa → la voce sta a y della prima riga, alta 108; carte 4–5 alla stessa posizione di prima della voce; Narrator della carta 0 contiene «Aspetta»; risposta → la voce sparisce e le carte non si sono mosse.
  - `test_ui::griglia_quattro_moduli_invariata`: con 4 moduli posizioni e orologio grande identici a oggi (confronto con le costanti del Task 8 di F1).
- [ ] **Step 2: eseguirli e vederli fallire.**
- [ ] **Step 3: implementare** `righe`, `coperta`, i posti `p4`…`p7` come posti fissi (stessa struttura di `p0`…`p3`), la y delle righe (`y-carte` della prima riga = altezza − 2 × 108 − 8 con 2 righe), la voce alta 108 sulla prima riga con 5+ moduli, l'ora nella riga alta (`ora-riga-visibile`) con 5+ moduli. Narrator della carta: «modulo k di n» col totale vero.
- [ ] **Step 4: suite e clippy verdi.**
- [ ] **Step 5: CHANGELOG («G0, Task 2») e commit** `feat(panoramica): griglia a due righe da 5 a 8 moduli (G0.2)`.

### Task G0.3: Orologio oltre 4 moduli (compatti e «Tutte le app»)

**Files:**
- Modify: `crates/assistente/src/moduli/panoramica.rs` (`fascia`, compatti), `crates/assistente/ui/guscio/panoramica.slint` (`Fascia` coi 3 compatti e «Tutte le app»), `crates/assistente/src/ponte/con_moduli.rs`, `crates/assistente/ui/pannello.slint` (D2)
- Test: `mod test` di `moduli/panoramica.rs`; `test_ui.rs`

**Interfaces:**
- Consumes: `Registro` (ordine, `fissato` da `ConfigModulo`, toni), `Tono::parola`.
- Produces:
  ```rust
  pub const ID_COMPATTO: i32 = 350;   // + i, i in 0..3
  pub const ID_TUTTE: i32 = 360;
  pub struct Compatto { pub id: &'static str, pub nome_breve: String, pub valore: String, pub tono: Tono, pub narratore: String }
  pub struct DivisioneOrologio { pub tessere: Vec<&'static str>, pub compatti: Vec<Compatto>, pub altri: usize, pub tutte: bool }
  /// Tessere = i primi 4 fissati nell'ordine; compatti = gli altri con tono sopra Calmo, al più 3, nell'ordine;
  /// `altri` = quanti ne restano con qualcosa da dire; `tutte` = vero con più di 4 moduli.
  pub fn dividi_orologio(registro: &Registro) -> DivisioneOrologio;
  ```
  In Slint: struct `CompattoUi { id, nome-breve, valore, tono, narratore }`, proprietà `compatti: [CompattoUi]` (3 posti fissi), `compatti-altri: string` («+2»), `tutte-le-app: bool`, callback `scelta(int)` con `ID_COMPATTO + i` / `ID_TUTTE`.

- [ ] **Step 1: test che falliscono**
  - `panoramica::test::orologio_con_sei_moduli`: 6 moduli fissati, il 5° Attivo, il 6° Calmo → tessere i primi 4, un compatto (il 5°, valore = parola del tono), `altri == 0`, `tutte`.
  - `panoramica::test::compatti_al_piu_tre`: 8 moduli, gli ultimi 4 tutti sopra Calmo → 3 compatti nell'ordine, `altri == 1`.
  - `panoramica::test::non_fissato_non_e_tessera`: con il 2° non fissato, le tessere sono 1°, 3°, 4°, 5°.
  - `test_ui::tutte_le_app_mostra_la_griglia`: Orologio con 5 moduli, `scelta(ID_TUTTE)` → la Panoramica è in Griglia a due righe; scegliendo la scheda Panoramica o riaprendo il pannello torna l'Orologio (D2).
  - `test_ui::orologio_quattro_moduli_invariato`: con 4 moduli niente compatti né «Tutte le app», fascia come oggi.
- [ ] **Step 2: eseguirli e vederli fallire.**
- [ ] **Step 3: implementare** `dividi_orologio`, i compatti nella `Fascia` (3 posti fissi a destra del testo, prima degli avvisi), «+N» e «Tutte le app» (pulsante testo), il clic su un compatto apre il suo modulo (o la Griglia se non ha pagina), `ordine_tab` coi nuovi bersagli dopo le tessere (spec §5.9: … carte → compatti → schede …).
- [ ] **Step 4: suite e clippy verdi.**
- [ ] **Step 5: CHANGELOG («G0, Task 3») e commit** `feat(panoramica): orologio coi compatti e «Tutte le app» oltre 4 moduli (G0.3)`.

### Task G0.4: chiusura di G0

- [ ] **Step 1:** revisione della fetta (Opus) sul diff `7cf4574..HEAD`; correzioni in commit separati.
- [ ] **Step 2:** misura a riposo con 4 moduli veri contro l'exe di `41658fa` (soglie delle Global Constraints): nessun cambio atteso. Esito nel CHANGELOG («G0, chiusura»).
- [ ] **Step 3:** commit `docs(g0): chiusura della fetta`. Nessuna prova dal vivo (D9).

---

## G1 · interfaccia comune e Musica

### Task G1.1: `trait Modulo`, moduli spegnibili e interruttori

**Files:**
- Create: `crates/assistente/src/moduli/modulo.rs`
- Modify: `crates/casa-core/src/config.rs:83-88` (`attivo`), `crates/assistente/src/moduli/registro.rs` (salta gli spenti), `crates/assistente/src/moduli/mod.rs` (`MUSICA`, `disponibili()` la include solo su Windows; `Riassunto.misura`), `crates/assistente/ui/voci.slint` (`ModuloUi.misura: float`), `crates/assistente/ui/guscio/carta.slint` (linea dell'avanzamento), `crates/assistente/ui/impostazioni.slint` (sezione Isola, gruppo «MODULI»), `crates/assistente/src/finestra_impostazioni.rs`
- Test: `mod test` di `registro.rs` e `modulo.rs`; `crates/casa-core` (config); `test_ui.rs`

**Interfaces:**
- Produces:
  ```rust
  // casa-core/src/config.rs
  pub struct ConfigModulo { pub id: String, pub fissato: bool, #[serde(default = "vero")] pub attivo: bool }
  // moduli/modulo.rs
  pub trait Modulo {
      fn identita(&self) -> &'static Identita;
      fn avvia(&mut self);
      fn ferma(&mut self);
      fn riassunto(&self, ora: Instant) -> Riassunto;
      fn azione(&mut self, id: &str) -> bool;                      // vero se l'ha eseguita
      fn attivita(&self, ora: Instant) -> Vec<Attivita> { Vec::new() }
      fn prossimo_cambio(&self, ora: Instant) -> Option<Duration> { None }  // sveglia singola del ponte
  }
  /// I moduli che si possono spegnere (D4).
  pub fn spegnibile(id: &str) -> bool;
  // moduli/mod.rs
  pub const MUSICA: Identita = Identita { id: "musica", nome: "Musica", nome_breve: "Musica", icona: "musica" };
  pub struct Riassunto { /* campi di oggi */ pub misura: Option<f32> }   // 0..=1
  ```
  Ordine predefinito su Windows: `[AGENTI, MUSICA, CASA, PC, COLLEGAMENTI]`; altrove i 4 di oggi.

- [ ] **Step 1: test che falliscono**
  - `config::test::attivo_predefinito_vero`: un JSON senza `attivo` legge `attivo: true`.
  - `registro::test::modulo_spento_assente_ovunque`: config con `musica` `attivo: false` → `ordine_id()` senza «musica», `moduli_ui()` senza la sua carta.
  - `modulo::test::spegnibili_solo_i_nuovi`: `spegnibile("musica")` vero; `agenti`, `casa`, `pc`, `collegamenti` falsi.
  - `moduli::test::misura_fuori_intervallo_rifiutata`: `controlla` rifiuta `misura: Some(1.2)` e `Some(-0.1)`.
  - `test_ui::interruttore_musica_in_isola`: nella sezione Isola c'è il gruppo «MODULI» con l'interruttore «Musica» (nome per Narrator «Musica»), che chiama `cambia-modulo-attivo("musica", false)`; su Linux e macOS il gruppo non c'è.
  - `test_ui::carta_con_avanzamento`: una carta con `misura: 0.5` disegna la linea larga metà della carta; con `-1` nessuna linea.
- [ ] **Step 2: eseguirli e vederli fallire.**
- [ ] **Step 3: implementare** il campo `attivo` (salvato solo se falso, come `fissato`), il registro che salta gli spenti, `trait Modulo` e `spegnibile`, `Riassunto.misura` (default `None` nei moduli di oggi) con `ModuloUi.misura` (−1 = nessuna), la linea alta 2 in fondo alla carta col token del tono, il gruppo «MODULI» e il salvataggio della scelta nella configurazione; cambiarla ricostruisce il registro e avvia/ferma il modulo (G1.4 lo collega alla Musica).
- [ ] **Step 4: suite e clippy verdi.**
- [ ] **Step 5: CHANGELOG («G1, Task 1») e commit** `feat(moduli): trait Modulo, moduli spegnibili e avanzamento nella carta (G1.1)`.

### Task G1.2: il modulo Musica come funzione pura

**Files:**
- Create: `crates/assistente/src/moduli/musica.rs` (con `mod test`); icone `crates/assistente/assets/icone/lucide/{music,play,pause}.svg` e la loro voce in `pannello::icona`
- Modify: `crates/assistente/src/moduli/mod.rs` (`pub mod musica;`)

**Interfaces:**
- Produces:
  ```rust
  pub const AVVIA_PAUSA: &str = "musica.avvia_pausa";
  pub const PAUSA_SPARISCE: Duration = Duration::from_secs(5);
  pub const DIMENTICA_DOPO: Duration = Duration::from_secs(10 * 60);
  #[derive(Debug, Clone, Copy, PartialEq, Eq)] pub enum Riproduzione { Suona, Pausa, Ferma }
  #[derive(Debug, Clone, PartialEq)]
  pub struct Brano { pub titolo: String, pub artista: String, pub app_id: String,
                     pub riproduzione: Riproduzione, pub dal: Instant,              // ultimo cambio di riproduzione
                     pub tempo: Option<Tempo>, pub copertina: bool }
  #[derive(Debug, Clone, Copy, PartialEq)]
  pub struct Tempo { pub posizione: Duration, pub durata: Duration, pub letto_alle: Instant }
  pub fn nome_app(app_id: &str) -> String;                                         // D8
  pub fn avanzamento(t: &Tempo, suona: bool, ora: Instant) -> f32;                 // 0..=1, ferma in pausa
  pub fn riassunto(brano: Option<&Brano>, ora: Instant) -> Riassunto;
  pub fn attivita(brano: Option<&Brano>, ora: Instant) -> Option<Attivita>;        // modulo «musica», dal: None
  pub fn prossimo_cambio(brano: Option<&Brano>, ora: Instant) -> Option<Duration>; // fine di PAUSA_SPARISCE / DIMENTICA_DOPO
  ```
  Testi: nessuna sessione o brano dimenticato → `Riassunto::primo_avvio`-like con tono `Vuoto`, titolo «—», riga «Niente in riproduzione», nessuna azione. Suona → tono `Attivo`, titolo = titolo del brano accorciato, riga «artista · app» (solo «app» se l'artista è vuoto), azione Pausa (icona `pause`, testo «Pausa»). Pausa → tono `Calmo`, riga uguale, azione «Riproduci» (icona `play`). `r1.fatto` = titolo intero accorciato (≤ 32), `r1.valore` vuoto. Attività: `nome` = titolo accorciato a 24 caratteri, `resto` = artista o app, solo se `Suona` o in pausa da meno di `PAUSA_SPARISCE`.

- [ ] **Step 1: test che falliscono**
  - `sessione_assente_niente_in_riproduzione`: `riassunto(None, t)` → «—», «Niente in riproduzione», nessuna azione; `attivita(None, t)` è `None`.
  - `suona_e_pausa`: un brano che suona → tono Attivo, azione `AVVIA_PAUSA` col testo «Pausa»; lo stesso in pausa → Calmo, «Riproduci».
  - `attivita_sparisce_dopo_la_pausa`: in pausa da 4 s → c'è; da 5 s → no; `prossimo_cambio` a 4 s dalla pausa dice 1 s.
  - `dimenticato_dopo_dieci_minuti`: in pausa da 10 min → riassunto «Niente in riproduzione».
  - `avanzamento_si_ferma_in_pausa`: posizione 60 s su 240 letta a `t`; suona, a `t + 60 s` → 0,5; in pausa → 0,25; oltre la durata → 1,0; senza `tempo` → `misura: None`.
  - `titoli_strani`: titolo vuoto → «Brano senza titolo»; artista vuoto → riga «Spotify» senza « · »; titolo di 200 caratteri con emoji → `controlla("musica", …)` è `Ok` e il nome dell'attività ha al più 24 caratteri.
  - `nomi_delle_app`: `Spotify.exe`→«Spotify», `MSEdge`→«Edge», `chrome`→«Chrome», `SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify`→«Spotify», `foobar2000.exe`→«Foobar2000».
  - `carte_senza_ridisegno_al_secondo` esteso: il riassunto della Musica che suona è uguale a `t` e a `t + 1 h` (l'avanzamento sta in `misura`, non nel testo) e non contiene «n:n».
- [ ] **Step 2: eseguirli e vederli fallire.**
- [ ] **Step 3: implementare** le funzioni (accorciare con `misura::accorcia` e `riga`, come gli altri moduli).
- [ ] **Step 4: suite e clippy verdi.**
- [ ] **Step 5: CHANGELOG («G1, Task 2») e commit** `feat(musica): il modulo come funzione pura (G1.2)`.

### Task G1.3: il servizio media di Windows

**Files:**
- Create: `crates/assistente/src/sistema/media.rs` (`#[cfg(windows)]` per la parte WinRT; parte pura testabile ovunque)
- Modify: `crates/assistente/Cargo.toml` (feature `Media_Control`, `Storage_Streams`, `Graphics_Imaging` della dipendenza `windows`), `crates/assistente/src/sistema/mod.rs`

**Interfaces:**
- Produces:
  ```rust
  #[derive(Debug, Clone, PartialEq)]
  pub struct LetturaMedia { pub titolo: String, pub artista: String, pub app_id: String,
                            pub riproduzione: Riproduzione, pub tempo: Option<(Duration, Duration)>,  // posizione, durata
                            pub copertina: Option<Copertina> }
  #[derive(Debug, Clone, PartialEq)] pub struct Copertina { pub lato: u32, pub bgra: Vec<u8> }  // 64 × 64
  pub enum ComandoMedia { AvviaPausa, Ferma }
  /// Parte pura: dagli stati di Windows (`GlobalSystemMediaTransportControlsSessionPlaybackStatus`) ai nostri.
  pub fn riproduzione_da(stato: i32) -> Riproduzione;
  /// Parte pura: tempo valido solo se la durata è > 0 e la posizione ≤ durata + 2 s.
  pub fn tempo_da(inizio: Duration, fine: Duration, posizione: Duration) -> Option<(Duration, Duration)>;
  #[cfg(windows)] pub struct Media { /* thread «media» + canale dei comandi */ }
  #[cfg(windows)] impl Media {
      pub fn avvia(consegna: fn(Option<LetturaMedia>)) -> Media;   // None = nessuna sessione
      pub fn comanda(&self, c: ComandoMedia);
  }
  #[cfg(windows)] impl Drop for Media { /* Ferma + join */ }
  ```

- [ ] **Step 1: leggere la documentazione** (learn.microsoft.com) e citarla in testa al file con la data: `GlobalSystemMediaTransportControlsSessionManager` (`RequestAsync`, `GetCurrentSession`, `CurrentSessionChanged`), `GlobalSystemMediaTransportControlsSession` (`TryGetMediaPropertiesAsync`, `GetPlaybackInfo`, `GetTimelineProperties`, `TryTogglePlayPauseAsync`, `SourceAppUserModelId`, `MediaPropertiesChanged`, `PlaybackInfoChanged`, `TimelinePropertiesChanged`), `GlobalSystemMediaTransportControlsSessionTimelineProperties` (`StartTime`, `EndTime`, `Position`, `LastUpdatedTime`), `BitmapDecoder.CreateAsync`, `BitmapTransform` (`ScaledWidth`, `ScaledHeight`, `InterpolationMode`), `GetPixelDataAsync`. Annotare: requisiti di sistema, thread/apartment richiesto, se gli eventi arrivano su thread di Windows, come si cancellano i gestori (`Remove…` col token). Il modo di attendere un'operazione asincrona nel crate `windows` 0.62 si verifica sulla sua documentazione.
- [ ] **Step 2: test che falliscono** (parte pura): `riproduzione_da` (4 = Suona, 5 = Pausa, gli altri = Ferma, valori sconosciuti = Ferma); `tempo_da` (durata 0 → None; posizione oltre la fine di 10 s → None; normale → Some).
- [ ] **Step 3: vederli fallire, poi implementare** la parte pura e il thread `media`: ascolta `CurrentSessionChanged` e i tre eventi della sessione corrente (ricollegandoli al cambio di sessione, togliendo i gestori vecchi), ogni evento manda un segnale al thread che rilegge e consegna con `slint::invoke_from_event_loop`; la copertina si rilegge **solo** se titolo, artista o app cambiano; nessun timer; `Ferma` toglie i gestori e chiude il thread. I gestori fanno solo un `send` sul canale (nessun lavoro sul thread di Windows).
- [ ] **Step 4: suite e clippy verdi sui tre sistemi** (fuori da Windows il file compila solo la parte pura, usata dai test).
- [ ] **Step 5: prova manuale breve** (solo lettura, nessun comando): un programma di prova `cargo run -p assistente --example media_leggi` stampa per 30 s le letture con un brano che **Paolo** fa partire su richiesta; altrimenti si salta e lo si dice. Esito nel CHANGELOG. Il programma di prova si toglie prima del commit.
- [ ] **Step 6: CHANGELOG («G1, Task 3») e commit** `feat(media): servizio media di Windows sul thread «media» (G1.3)`.

### Task G1.4: la Musica nel ponte

**Files:**
- Create: `crates/assistente/src/ponte/con_musica.rs`
- Modify: `crates/assistente/src/ponte.rs` (stato, `scegli_pillola`), `crates/assistente/src/ponte/con_claude.rs:1367` (`attivita_e_fatti` aggiunge quelle della Musica), `crates/assistente/src/ponte/con_moduli.rs:342` (`azione_modulo_alle`: `("musica", AVVIA_PAUSA)`; clic sul corpo della carta), `crates/assistente/src/main.rs`

**Interfaces:**
- Consumes: `musica::{riassunto, attivita, prossimo_cambio, AVVIA_PAUSA}` (G1.2), `Media`, `LetturaMedia`, `ComandoMedia` (G1.3), `trait Modulo` e `spegnibile` (G1.1), volume esistente (`sistema::volume`).
- Produces: `struct ModuloMusica` che implementa `Modulo`; nel ponte `fn musica_letta(&self, l: Option<LetturaMedia>)`, `fn musica_copertina(&self) -> Option<slint::Image>`, `fn musica_in_primo_piano(&self)` (D7), sveglia singola da `prossimo_cambio`.

- [ ] **Step 1: test che falliscono** (ponte di prova, `ponte::test`, con letture finte consegnate a mano)
  - `lettura_aggiorna_carta_e_pillola`: una lettura «suona» → carta Musica col titolo, pillola in attività Musica (con `ordine` [agenti, musica, …] e nessuna sessione di Claude).
  - `claude_prima_della_musica`: una sessione di Claude al lavoro e la Musica che suona → la pillola mostra Claude con «+1» (ordine predefinito).
  - `copertina_vecchia_non_resta`: brano A con copertina, poi brano B senza → la copertina del ponte è `None`.
  - `comando_senza_sessione_ignorato`: `azione_modulo("musica", AVVIA_PAUSA)` con l'ultima lettura `None` non manda comandi (comandi registrati da un finto `Media`).
  - `spegnere_la_musica_ferma_il_thread`: con la Musica che suona, `cambia-modulo-attivo("musica", false)` → finto `Media` fermato, nessuna attività, nessuna carta.
  - `sveglia_dopo_la_pausa`: in pausa, il ponte arma una sveglia singola a `PAUSA_SPARISCE`; allo scatto la pillola torna a riposo.
- [ ] **Step 2: vederli fallire.**
- [ ] **Step 3: implementare**: `Media` si avvia all'avvio se la Musica è attiva e si ferma quando la si spegne; ogni lettura aggiorna il brano (`dal` cambia solo se cambia la riproduzione), il registro (solo se il riassunto cambia) e la pillola (`aggiorna_umore`); la `misura` della carta si ricalcola al più ogni 5 s solo a pannello aperto (D5); avvia/pausa manda `ComandoMedia::AvviaPausa`; clic sul corpo → D7. Dietro un tratto o un parametro per poter iniettare un `Media` finto nei test.
- [ ] **Step 4: suite e clippy verdi.**
- [ ] **Step 5: CHANGELOG («G1, Task 4») e commit** `feat(musica): la Musica nel ponte, nella carta e nell'arbitro (G1.4)`.

### Task G1.5: la Musica nella pillola (copertina, clic, avanzamento)

**Files:**
- Modify: `crates/assistente/ui/pillola.slint` (copertina al posto di `icona-modulo`, zona di clic, linea d'avanzamento), `crates/assistente/src/pillola.rs` (`VistaPillola`: `copertina`, `avanzamento`), `crates/assistente/src/ponte.rs` (scrittura e timer dell'attività), `crates/assistente/src/arbitro.rs` (`Attivita.copertina: bool`; `false` in `claude::attivita_di_agenti` e nei costruttori dei test), `crates/assistente/src/moduli/musica.rs` (vero se il brano ha la copertina)
- Test: `mod test` di `pillola.rs`; `test_ui.rs`

**Interfaces:**
- Consumes: `musica_copertina`, `musica::avanzamento` (G1.2, G1.4).
- Produces: in Slint `in property <image> copertina; in property <bool> con-copertina; in property <float> avanzamento: -1; callback copertina-premuta();`; in Rust `pub const PASSO_AVANZAMENTO: Duration = Duration::from_secs(2);`.

- [ ] **Step 1: test che falliscono**
  - `test_ui::pillola_musica_copertina`: attività Musica con copertina → l'immagine 16 × 16 al posto dell'icona del modulo, angoli r 4; senza copertina l'icona `music`.
  - `test_ui::clic_sulla_copertina_avvia_pausa`: clic nella zona della copertina → `copertina-premuta` (non `cliccata`); clic sul nome → `cliccata` (apre il pannello come oggi). La copertina ha nome per Narrator «Pausa, <titolo>» e ruolo pulsante.
  - `test_ui::avanzamento_in_pillola`: `avanzamento: 0.25` → linea alta 2 in fondo alla pillola d'attività larga un quarto; `-1` → nessuna linea.
  - `pillola::test::avanzamento_solo_se_visibile`: la vista calcola l'avanzamento solo per l'attività Musica mostrata; `prossimo_ridisegno` = `PASSO_AVANZAMENTO` solo se c'è durata e la pillola è visibile, altrimenti `None`.
- [ ] **Step 2: vederli fallire.**
- [ ] **Step 3: implementare**; l'avanzamento usa lo stesso timer dell'attività (oggi solo per il cronometro) con passo 2 s quando la Musica è mostrata e visibile; ritirata, nascosta o a riposo: fermo.
- [ ] **Step 4: suite e clippy verdi.**
- [ ] **Step 5: CHANGELOG («G1, Task 5») e commit** `feat(pillola): copertina, clic e avanzamento della Musica (G1.5)`.

### Task G1.6: chiusura di G0 + G1

- [ ] **Step 1:** revisione finale (Opus) sul diff `7cf4574..HEAD` contro la spec e questo piano; ondata di correzione in commit separati; ri-revisione delle correzioni.
- [ ] **Step 2:** misure a riposo e con musica che suona (pannello chiuso e aperto) contro l'exe di `41658fa`, a schermo sbloccato: RAM privata e CPU; il costo del thread `media` riportato a parte. Esiti nel CHANGELOG («G0 + G1, chiusura»).
- [ ] **Step 3:** exe di prova in scratchpad per Paolo; **prova dal vivo con Paolo**: carta e pillola con un brano vero, avvia/pausa dalla carta e dalla copertina, rotella del volume, brano che cambia, app chiusa, Musica spenta in Impostazioni, Claude al lavoro insieme alla musica («+1»), permesso con 5 moduli (copre la prima riga), Orologio con 5 moduli.
- [ ] **Step 4:** correzioni dalla prova; push solo con l'ok di Paolo.
