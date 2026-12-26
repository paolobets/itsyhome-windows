# H3 · Agenda e Mail con l'account Google — piano di realizzazione

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Paolo collega il suo account Google dalle Impostazioni e vede nell'isola il prossimo impegno (carta, pillola, pagina, avviso N minuti prima) e quante mail ha da leggere (carta, avviso), in sola lettura e senza che isola possa leggere una mail.

**Architecture:** un crate nuovo senza interfaccia, `crates/api-google`, contiene l'elenco chiuso delle chiamate, i tipi delle risposte e il collegamento OAuth (PKCE, ascoltatore su 127.0.0.1). In `assistente` una cassaforte DPAPI tiene i segreti; `ponte/con_google.rs` tiene lo stato dell'account e le letture (un thread per giro, consegna con `invoke_from_event_loop`); Agenda e Mail sono due moduli vivi col contratto `Modulo`, con le decisioni in funzioni pure. Nessun timer nuovo: le letture partono dal giro da 5 s che c'è già, gli avvisi dalla sveglia singola dei moduli.

**Tech Stack:** Rust 2021 (1.100 in locale, stable in CI, `clippy -D warnings` su Windows, Linux e macOS), Slint `=1.18.1`, `ureq` 3 + `rustls` 0.23 (ring) come `api-claude`, `windows-sys` 0.52 (DPAPI), `windows` 0.62.2 (scelta del file). **Nessun pacchetto nuovo nel Cargo.lock** oltre ad `api-google`.

**Spec:** `docs/superpowers/specs/2026-12-16-assistente-punti-restanti-design.md`: §1, §3.4–3.5, §4, §7 (H3.1, H3.2), §8, §9, §10 (scelte 1, 6, 7).

**Numerazione:** Task 1–4 = H3.1, Task 5–7 = H3.2, Task 8 = chiusura. Nel CHANGELOG «H3, Task N», nei commit `(H3, Task N)`. **BASE** = l'ultimo commit prima del Task 1 (il commit di questo piano).

## Domande per Paolo

Non fermano lo sviluppo: gli esecutori procedono col valore indicato e Paolo conferma al test finale.

1. **Il permesso per i numeri della Mail si chiama «Vedere e modificare le etichette».** Paolo ha chiesto «sola lettura», ma la schermata di Google per `gmail.labels` dirà «See and edit your email labels». Gli altri permessi che `labels.get` accetta danno accesso ai messaggi o alle loro intestazioni e sono «restricted» (`gmail.readonly`, `gmail.metadata`); `gmail.labels` è il solo «non-sensitive» e non dà accesso a nessuna mail. **Raccomandazione, e valore con cui si procede:** tenere `gmail.labels`. isola non ha nessuna chiamata che modifichi etichette (H3-6) e la sezione lo dice prima del collegamento (D9).

## Verifiche sulle pagine ufficiali (lette il 26/12/2026)

Il task che usa un fatto lo ricopia in testa al modulo con URL e data.

| # | Cosa | Esito | Pagina |
|---|---|---|---|
| 1 | Nomi e classe degli scope | I nomi della spec sono esatti. `gmail.labels`: non sensibile. Classe dei due scope del Calendario: **non trovata** su queste pagine (la mostra la Console) | https://developers.google.com/identity/protocols/oauth2/scopes · https://developers.google.com/workspace/gmail/api/auth/scopes · https://developers.google.com/workspace/calendar/api/auth |
| 2 | `labels.get` con `gmail.labels` | Ammesso. `threadsUnread` = conversazioni non lette. Che i contatori ci siano per `CATEGORY_*`: **non trovato** → un campo assente vale «non si sa», mai zero | https://developers.google.com/workspace/gmail/api/reference/rest/v1/users.labels/get · …/v1/users.labels |
| 3 | Loopback e PKCE | `http://127.0.0.1:<porta>` ammesso per «Desktop app»; verifier 43–128 caratteri; S256; `state`. `access_type` e `prompt` **non stanno lì** ma nella pagina web-server | https://developers.google.com/identity/protocols/oauth2/native-app · https://developers.google.com/identity/protocols/oauth2/web-server |
| 4 | Scambio, rinnovo, revoca, scadenze | Come la spec; `client_secret` è **opzionale**; il refresh token cade dopo 7 giorni «in prova», 6 mesi senza uso, revoca o **cambio password** (scope Gmail) | https://developers.google.com/identity/protocols/oauth2/native-app · https://developers.google.com/identity/protocols/oauth2 |
| 5 | `id_token` senza verifica della firma | Ammesso se arriva dal token endpoint su TLS; restano `iss`, `aud`, `azp` se c'è, `exp` | https://openid.net/specs/openid-connect-core-1_0.html · https://developers.google.com/identity/openid-connect/openid-connect |
| 6 | Calendario: parametri e campi | Come la spec. Una pagina può essere incompleta: lo dice `nextPageToken`. `maxAttendees=1` rende il solo partecipante. Un `fields` errato dà 400. `accessNotConfigured`: **non trovato** | https://developers.google.com/workspace/calendar/api/v3/reference/events/list · …/reference/calendarList/list · …/reference/events · https://developers.google.com/workspace/calendar/api/guides/performance · …/guides/errors |
| 7 | DPAPI | Come la spec, ma `CryptUnprotectData` «in some cases may succeed with corrupted output»: serve un controllo d'integrità nostro (D1) | https://learn.microsoft.com/en-us/windows/win32/api/dpapi/nf-dpapi-cryptprotectdata · …/nf-dpapi-cryptunprotectdata |

## Decisioni del piano (da riportare a Paolo nel test finale)

**Cassaforte e account**
- **D1 · Integrità.** Dentro il testo in chiaro cifrato: `b"isola1"` + SHA-256 del segreto + segreto. Alla lettura si ricontrolla tutto; se non torna → `Rotta`, mai un valore. *(Aggiunta alla spec, verifica 7.)*
- **D2 · Un file del client senza `client_secret` è valido** (verifica 4): `google.client` non si scrive e il campo non si manda.
- **D3 · Scollega cancella prima in locale, poi revoca** con il token tenuto in memoria per quella sola chiamata: così la cancellazione avviene «comunque», anche se isola si chiude a metà. Restano il `client_id` e `google.client` (riga 1 della sezione): Paolo può ricollegarsi senza cercare il file. Un file nuovo sostituisce entrambi e scollega l'account.
- **D4 · Generazione.** Come `api_generazione` in `con_claude/api.rs`: collegare, scollegare o cambiare file aumenta `google_generazione`; ogni risultato di una generazione vecchia si scarta. Il thread di lettura legge la cassaforte solo per rinnovare e **non la scrive mai**; scrive solo il thread dell'interfaccia.
- **D5 · L'access token** sta in `Arc<Accesso>`, uno nuovo per generazione: un thread rimasto indietro scrive in un oggetto che nessuno legge più.
- **D6 · Permessi tolti nel consenso.** Agenda accesa solo se `scope` contiene **entrambi** quelli del Calendario, Mail solo con `gmail.labels`. Manca uno: frase nella sezione («La Mail non è stata autorizzata: ricollega e lascia la casella spuntata.»; per l'Agenda «L'Agenda non è stata autorizzata: ricollega e lascia le caselle spuntate.»), nessuna lettura di quel modulo.
- **D7 · Scelta del file** con `IFileOpenDialog` (`windows` 0.62.2, due feature in più) su un thread STA suo, dietro un'interfaccia: `rfd` non è nel lock e non serve.

**Sezione**
- **D8 · Account Google = sezione 9**, subito dopo «Agenti» (sezione 4) nel gruppo «MODULI», solo Windows; `nomi-sezioni` ha un decimo nome. Si usa la proprietà `con-focus`, che già vale `cfg!(windows)` (`con_guardiano.rs`), senza una seconda proprietà uguale: `ordine-sezioni` con Focus `[3, 8, 7, 4, 9, 0, 1, 2, 5, 6]`, `posto-sezione` con Focus `[5, 6, 7, 0, 3, 8, 9, 2, 1, 4]`; senza Focus l'ordine resta e a `posto-sezione` si aggiunge uno `0` in fondo. Icona: quella della Mail.
- **D9 · Sotto «Collega Google»** la frase della spec, più: «Google scriverà che isola può modificare le etichette: è il permesso più piccolo che dà i numeri. isola le legge e basta.» Durante l'attesa il pulsante è «Annulla».

**Moduli**
- **D10 · Ordine di serie:** Agenda e Mail **in fondo** (`[AGENTI, FOCUS, MUSICA, CASA, PC, COLLEGAMENTI, AGENDA, MAIL]`): la Panoramica di oggi non si sposta. Con l'Agenda il dock ha 6 moduli più la Panoramica (il limite è 6) e la Griglia 8 carte (il limite è 8).
- **D11 · Letture nel giro da 5 s** (`Servizi::controlla`, accanto a `focus_controlla_fine`), con scadenze in ora Unix: nessuna sveglia in più e dopo la sospensione le scadenze sono già passate. Un salto di oltre 60 s fra due giri = ritorno dalla sospensione: si legge se l'ultima lettura ha più di 2 min. Nessun account collegato = un solo confronto e nient'altro. *(La spec dice «sveglia singola» per le letture: qui costa meno.)*
- **D12 · Un solo lavoro alla volta**, con dentro ciò che è scaduto (Agenda, Mail o tutte e due) e un solo client per giro. Dopo un errore il passo è 1, 2, 4, 8, poi 15 min (Mail: 2, 4, 8, poi 10). «Riprova» legge subito.
- **D13 · Eventi.** `fields` ha in più `nextPageToken` e `eventType`, la richiesta `maxAttendees=1`; al più 4 pagine per calendario e 200 eventi in tutto. Si escludono anche i `workingLocation` («Ufficio», «Casa»: non sono impegni).
- **D14 · Evento della carta:** il primo con ora che non è finito e non è iniziato da più di 10 min; senza, uno di tutto il giorno di oggi; poi i giorni dopo. La pillola invece tiene l'evento fino alla fine; fra due in corso, quello iniziato per ultimo.
- **D15 · Precedenza in pillola: quella dell'arbitro di oggi.** Agenda è un'attività come le altre, quindi viene dopo Agenti, Focus e Musica secondo l'ordine dei moduli. L'avviso invece allarga la pillola comunque; il limite di 10 min per modulo (`RIALLARGA_DOPO`) resta: un secondo evento vicino manda la notifica e va in Coda, ma non riallarga.
- **D16 · Avviso evento.** Chiave = calendario + id + inizio: rilettura = niente doppione, evento spostato = avviso nuovo e via quello vecchio, evento cancellato o rifiutato = la voce sparisce. Se isola parte dentro la finestra, avvisa una volta coi minuti veri («Tra 4 min · …»). Con N = 0: «Adesso · …», non oltre 2 min dall'inizio. La voce si toglie all'inizio dell'evento (con N = 0, 5 min dopo). Il dettaglio porta l'ora («Alle 15:00 · Lavoro»), così resta vera anche se il titolo invecchia.
- **D17 · Avviso Mail.** Il primo numero dopo l'avvio o il collegamento è la base, senza avviso. Quando il numero sale: «N nuove mail» (o «1 nuova mail»), con N = salita dalla base. Se sale ancora con la voce in attesa, la voce si toglie e si rimette col totale. Se il numero torna alla base o sotto, la voce sparisce. Aprire Gmail o archiviare porta la base al numero di adesso.
- **D18 · Fonti delle voci:** varianti nuove `Fonte::Google`, `Fonte::Agenda`, `Fonte::Mail` (nessun campo nuovo in `Voce`: è un letterale protetto). «Ricollega Google» ha modulo `google`, che non è un modulo del registro: `Registro::nome` dice «Google». Id `google.ricollega`, `agenda.evento.<n>`, `mail.nuove`, con `n` progressivo in memoria. Nessun prefisso di oggi ci combacia; il tipo è sempre esplicito.
- **D19 · Gli indirizzi non viaggiano.** Voci, carte e righe portano solo id; al clic il modulo ritrova l'evento e ricontrolla il link (`link_ammesso`), poi `Ponte::apri_url`.
- **D20 · Scostamento da §1.5.** `Voce` e `Attivita` derivano `Debug` e porteranno il titolo di un evento; sono usate dai test protetti e non si toccano. Al loro posto: `Debug` a mano su tutti i tipi di H3 (anche `ConfigGoogle`, per l'email) e un test sul sorgente che i file di H3 non stampano voci, attività, eventi o risposte.
- **D21 · Schermo bloccato** = `QUNS_NOT_PRESENT` di `SHQueryUserNotificationState`, letto solo quando la Mail è scaduta e dentro il thread di lettura (mai sul thread dell'interfaccia).

## Global Constraints

- **Compilare solo da PowerShell**, con `$env:CARGO_BUILD_JOBS='4'; $env:CARGO_TARGET_DIR='C:\Work\Sviluppo\itsyhome-windows\target\agente'`, **la stessa cartella per implementatori e revisori** (lavorano uno alla volta). **Mai la target predefinita**: da `target\release` girano l'isola di Paolo e gli hook di Claude. Test e compilazioni in primo piano. Niente `cargo fmt`. Sorgenti con Edit/Write.
- **Sempre `--workspace`, mai `-p`:** `-p` sceglie funzioni diverse per `windows` e ricompila da capo un secondo insieme di dipendenze (misurato il 26/12: 228 s e alcuni GB). Per un test solo: `cargo test --workspace --bin assistente <filtro>` (circa 25 s) o `cargo test --workspace --lib <filtro>`.
- **Due test a tempo di `claude-hook`** (`senza_isola_esce_in_silenzio`, `barra_stampa_solo_la_riga`, limite 300 ms) possono fallire al primo avvio di un eseguibile appena compilato: si rilancia la suite una volta e lo si scrive nel rapporto; se rifalliscono è un errore vero.
- **Cancello verde** di ogni task: `cargo test --workspace`; `cargo clippy --workspace --all-targets -- -D warnings`; `python -I .superpowers/sdd/2026-12-25-assistente-h2-avvisi-per-tipo/verifica_permessi.py` → `0 test/aiutanti dei permessi cambiati`.
- **Permessi (§1.6):** un permesso bloccante passa sempre. I corpi dei test protetti non si toccano; i test nuovi sui permessi stanno nei **file nuovi** di H3. Le varianti nuove di `Fonte` obbligano ad aggiungere rami a due aiutanti **non** protetti: `arbitro::test::di` e `con_claude::test::voce_di_prova`; solo quello.
- **Git:** niente stash, push, tag, merge, `add -A`, `commit -a`. `git add` solo dei propri file per nome.
- **Processi:** si fermano solo per PID proprio, mai per nome.
- **Nessun effetto vero:** nessun esecutore apre un browser, usa un account Google, mostra un toast o una finestra di scelta del file, suona. Oggi `sistema::browser::apri` nei test aprirebbe un browser vero se un test dimentica `su_apri_url`: il **primo passo del Task 4** lo rende impossibile. Browser (`su_apri_url`), rete (`ClientGoogle::finto`), cassaforte (`CassaforteMemoria`), scelta del file, lavori di lettura e orologio hanno un finto. I test della cassaforte vera (solo `cfg(windows)`) scrivono solo in `tempfile::tempdir()`.
- **Piattaforme:** `api-google` compila e passa i test ovunque. In `assistente` le funzioni pure e il ponte di H3 stanno sotto `#[cfg(any(windows, test))]`, le API di Windows sotto `#[cfg(windows)]`; fuori da Windows moduli, sezione e tipi di avviso non esistono.
- **Segreti e contenuti:** mai in log, `Debug`, messaggi d'errore, Diagnosi o CHANGELOG token, codici, `state`, verifier, secret, email, titoli, nomi dei calendari, corpi delle risposte. Gli errori sono enum con frasi fisse.
- **Codice non ancora chiamato:** `#[allow(dead_code)] // tolto in H3, Task N`. `transmute` coi due tipi scritti. Le ore le passa il chiamante (`…_alle(ora)`).
- **Leggerezza (§1.2):** a riposo RAM privata ≤ +0,2 MB, CPU media ≤ 0,05 %, coi moduli accesi (§4.10).
- **CHANGELOG** a ogni task (sezione Unreleased v3). I commit finiscono con la riga di attribuzione indicata nel **proprio** system-reminder.

### Dipendenze (§1.1)

| Dove | Crate | Nel lock | Perché |
|---|---|---|---|
| radice | `api-google` 0.1.0 (nostro) | nuovo | elenco chiuso per Google, separato da `api-claude` che può solo leggere |
| `api-google` | `ureq` 3, `rustls` 0.23, `rustls-native-certs` 0.8, `serde`, `serde_json`, `chrono` | sì | stesse versioni e feature di `api-claude` |
| `api-google` | `ring` 0.17 | sì (0.17.14) | casuale e SHA-256; `std` non li ha |
| `api-google` | `base64` | sì (0.23.1) | base64url di state, challenge e `id_token` |
| `api-google` | `subtle` 2 | sì (2.6.1) | confronto dello state a tempo costante; in `ring` 0.17 è deprecato |
| `api-google` | `url` =2.5.8 | sì | codifica di query, moduli e segmenti; controllo dei link |
| `api-google`, `assistente` | `zeroize` 1 | sì (1.9.1) | azzerare i segreti senza che il compilatore lo tolga |
| `assistente` | `api-google`; `ring` 0.17 | sì | SHA-256 della cassaforte |
| `assistente` | feature `Win32_Security_Cryptography` di `windows-sys`; `Win32_UI_Shell`, `Win32_UI_Shell_Common` di `windows` | sì | DPAPI; scelta del file |

Se la risoluzione aggiungesse un pacchetto non ancora nel lock, il task si ferma e lo riporta.

## Modello delle minacce (OWASP ASVS 5.0 L2 dove applicabile)

| # | Minaccia (spec §4.9) | Difesa | Task → test |
|---|---|---|---|
| H3-1 | Codice intercettato sul loopback | Porta del sistema aperta prima del browser; PKCE S256 | T3 → `scambio_senza_verifier_rifiutato`, `porta_aperta_prima_dell_indirizzo` |
| H3-2 | CSRF, account dell'attaccante | `state` a tempo costante; chiusura al primo codice valido | T3 → `state_sbagliato_continua_ad_aspettare`, `secondo_callback_senza_ascoltatore` |
| H3-3 | Pagine web o DNS rebinding sull'ascoltatore | ≤ 5 min, ≤ 20 connessioni, solo `GET /?`, `Host` esatto e unico | T3 → `richieste_estranee_rifiutate`, `ascoltatore_scade_e_ha_un_tetto` |
| H3-4 | XSS nella pagina di ritorno | Pagine costanti, CSP `default-src 'none'` | T3 → `pagina_di_ritorno_statica` |
| H3-5 | Furto del refresh token | DPAPI, `Segreto` senza `Debug` del valore, access token in memoria | T1 → `segreto_senza_valore_nel_debug`, `file_senza_testo_in_chiaro` · T2 → `debug_senza_segreti` |
| H3-6 | Uso più ampio del permesso | Elenco chiuso `Chiamata`; due sole righe di rete | T2 → `sorgente_senza_scritture`, `solo_indirizzi_in_elenco` |
| H3-7 | Contenuti su disco o nei log | Eventi solo in memoria; `Debug` a mano; D20 | T5 → `nessun_file_con_titoli`, `debug_eventi_senza_contenuti` · T7 → `sorgenti_h3_senza_contenuti_nei_log` |
| H3-8 | Risposta manipolata o enorme | TLS, nessun redirect, tetti, parser tollerante | T2 → `redirect_non_seguito`, `risposta_oltre_il_tetto`, `json_ostile_senza_panico` |
| H3-9 | Titoli ostili o link malevolo | `testo_pulito`, limiti del contratto, `link_ammesso` al clic | T5 → `titoli_ostili_ripuliti`, `link_estraneo_non_si_apre` |
| H3-10 | Client secret estratto | Non confidenziale per le app installate; PKCE; mai nel repo | — solo dichiarata (T8 la scrive nel test finale) |
| H3-11 | File del client falso | Campi esatti; gli URL del file non si usano mai | T3 → `file_del_client_manomesso`, `url_del_file_mai_usati` |
| H3-12 | Revoca fallita | Cancellazione locale prima della revoca (D3) | T4 → `scollega_con_revoca_in_errore` |
| H3-13 | Refresh token scaduto o revocato | Voce «Ricollega Google», letture ferme | T4 → `invalid_grant_chiede_di_ricollegare` |

## Review Focus

1. **Un permesso bloccante con evento in pillola, avviso evento larga e pagina Agenda aperta** passa e si legge → `permesso_passa_con_agenda` (T5), `permesso_copre_la_pagina_agenda` (T6).
2. **«Scollega» con una lettura o un rinnovo in corso:** niente dati, token o voci che ricompaiono → `scollega_a_lettura_in_corso` (T5), `scollega_durante_il_collegamento` (T4).
3. **Sospensione, cambio dell'ora legale, mezzanotte, eventi a cavallo:** ore giuste, avviso né perso né doppio → `ora_legale_e_mezzanotte`, `ritorno_dalla_sospensione` (T5).
4. **In prova col server finto la cassaforte non si legge e il token finto va solo a 127.0.0.1;** fuori dalla prova le variabili non contano → `finta_solo_in_prova` (T5).
5. **Un campo che manca non diventa zero** (`threadsUnread`, `selected`, `scope`, `expires_in`) → `campo_assente_non_e_zero` (T2), `mail_non_disponibile` (T7).

## Mappa dei file

| File | Task | Cosa |
|---|---|---|
| `crates/assistente/src/sistema/cassaforte.rs` (nuovo) | 1 | DPAPI, `Segreto`, finto |
| `crates/api-google/` (nuovo): `lib.rs`, `client.rs`, `chiamate.rs`, `modello.rs`, `segreto.rs`, `server_finto.rs` | 2 | client ed elenco chiuso |
| `crates/api-google/src/collegamento.rs`, `file_client.rs` (nuovi) | 3 | OAuth, ascoltatore, JSON |
| `crates/casa-core/src/config.rs` | 4 | `ConfigGoogle` |
| `crates/assistente/src/ponte/con_google.rs`, `sistema/scegli_file.rs` (nuovi) | 4, 5, 7 | account, letture, scelta del file |
| `ui/impostazioni.slint`, `ui/icone.slint`, `finestra_impostazioni.rs`, `avvisi.rs`, `attenzione.rs`, `pillola.rs`, `ponte/con_avvisi.rs` | 4 | sezione 9, fonti, tipo «Ricollega Google» |
| `moduli/agenda.rs`, `ponte/con_agenda.rs` (nuovi), `moduli/mod.rs`, `moduli/modulo.rs`, `sistema/servizi.rs`, `main.rs` | 5 | modulo Agenda |
| `ui/impianti/agenda.slint`, `moduli/pagina_agenda.rs` (nuovi), `ui/voci.slint`, `ui/pannello.slint`, `ponte/con_pagine.rs` | 6 | pagina |
| `moduli/mail.rs`, `ponte/con_mail.rs` (nuovi), `sistema/schermo_bloccato.rs` (nuovo) | 7 | modulo Mail |
| `crates/api-google/examples/finto_google.rs` (nuovo), `CHANGELOG.md`, `docs/superpowers/test-finale-isola.md` | 8 | misure e chiusura |

---

### Task 1: la cassaforte

**Files:** Create `crates/assistente/src/sistema/cassaforte.rs`. Modify `sistema/mod.rs`, `crates/assistente/Cargo.toml` (`ring`, `zeroize`, la feature DPAPI). `Segreto` nasce qui e il Task 2 lo **sposta** in `api-google`, da dove lo usano tutti e due i crate.

**Interfaces — Produces:**
```rust
/// Byte segreti: azzerati al Drop, Debug = «Segreto(…)», niente Display, niente Clone.
pub struct Segreto(Zeroizing<Vec<u8>>);
impl Segreto { pub fn nuovo(v: Vec<u8>) -> Segreto; pub fn byte(&self) -> &[u8]; pub fn testo(&self) -> Option<&str>; }

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NomeSegreto { GoogleRefresh, GoogleClient }      // «google.refresh», «google.client»; anthropic.api arriva con H5
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErroreCassaforte { NonDisponibile, Rotta, Disco }  // frasi fisse in Display

pub trait Cassaforte: Send + Sync {
    fn salva(&self, nome: NomeSegreto, valore: &Segreto) -> Result<(), ErroreCassaforte>;
    fn leggi(&self, nome: NomeSegreto) -> Result<Option<Segreto>, ErroreCassaforte>;
    fn cancella(&self, nome: NomeSegreto) -> Result<(), ErroreCassaforte>;   // assente = Ok
}
#[cfg(windows)] pub struct CassaforteWindows { /* cartella «<dati locali>\segreti» */ }
#[cfg(test)]    pub struct CassaforteMemoria { /* più: letture contate, errore a comando */ }
```
La cartella è `avvio::cartella_locale(var).join("segreti")`: in prova sta nella cartella di prova. Valori: segreto ≤ 8 KB, file ≤ 16 KB; entropia `b"isola/cassaforte/1/" + nome`; `CRYPTPROTECT_UI_FORBIDDEN`, descrizione NULL; formato D1; `LocalFree` e azzeramento dei buffer in chiaro anche sugli errori; scrittura `<nome>.bin.tmp` + rename. Mai un ripiego in chiaro.

- [ ] **Step 1: test che falliscono** (`sistema::cassaforte::test`; quelli su DPAPI sotto `cfg(windows)` in `tempdir`):
  - `segreto_senza_valore_nel_debug` (H3-5): `format!("{:?}")` di `Segreto` e di `Option<Segreto>` non contiene il valore, né in testo né come byte.
  - `andata_e_ritorno`: salva → leggi uguale; sovrascrive; nessun `.tmp` rimasto; `leggi` di un nome mai scritto = `Ok(None)`; `cancella` due volte = `Ok`.
  - `file_senza_testo_in_chiaro` (H3-5): i byte del file non contengono il segreto né `isola1`.
  - `file_rotto_mai_un_valore` (D1): un byte girato in ogni posizione, file troncato, vuoto, di 1 MB → `Err(Rotta)`, mai `Ok(Some(_))`.
  - `integrita_nostra` (D1, pura, ovunque): `apri(chiudi(x)) == x`; impronta, intestazione o lunghezza cambiate → `Rotta`.
  - `un_file_non_vale_per_un_altro_nome`: `google.client.bin` copiato su `google.refresh.bin` → `Rotta`.
- [ ] **Step 2: vederli fallire. Step 3: implementare. Step 4: cancello verde.**
- [ ] **Step 5: CHANGELOG e commit** `feat(sistema): cassaforte DPAPI per i segreti nuovi (H3, Task 1)`.

---

### Task 2: il crate `api-google`

**Files:** Create `crates/api-google/{Cargo.toml,src/lib.rs,src/client.rs,src/chiamate.rs,src/modello.rs,src/segreto.rs,src/server_finto.rs}`. Modify `Cargo.toml` (radice, una riga), `Cargo.lock`, `crates/assistente/Cargo.toml`, `sistema/cassaforte.rs` (usa `api_google::Segreto`).

**Interfaces — Produces:**
```rust
pub enum Chiamata<'a> {                       // l'elenco chiuso (§4.6); costruisce lei metodo, host, percorso, query, tetto
    Scambio { client: &'a Client, codice: &'a Segreto, verifier: &'a Segreto, porta: u16 },
    Rinnovo { client: &'a Client, refresh: &'a Segreto },
    Revoca { token: &'a Segreto },
    Calendari { accesso: &'a Segreto, pagina: Option<&'a str> },
    Eventi { accesso: &'a Segreto, calendario: &'a IdCalendario, da: DateTime<Utc>, a: DateTime<Utc>, pagina: Option<&'a str> },
    Etichetta { accesso: &'a Segreto, quale: Etichetta },
}
pub enum Etichetta { Inbox, Personal, Updates, Promotions }
pub struct Client { pub id: String, pub segreto: Option<Segreto> }
pub struct IdCalendario(/* privato */);  impl IdCalendario { pub fn nuovo(s: &str) -> Option<IdCalendario> }  // 1–1024 caratteri, niente controlli

pub struct ClientGoogle { /* agente, base */ }
pub fn google() -> ClientGoogle;
pub fn finto(base: &str) -> Result<ClientGoogle, String>;          // solo http://127.0.0.1:<porta>
impl ClientGoogle {
    pub fn token(&self, c: &Chiamata) -> Result<RispostaToken, ErroreGoogle>;
    pub fn revoca(&self, token: &Segreto) -> Result<(), ErroreGoogle>;
    pub fn calendari(&self, accesso: &Segreto) -> Result<Vec<CalendarioLetto>, ErroreGoogle>;            // selected=true, ≤ 10
    pub fn eventi(&self, accesso: &Segreto, c: &IdCalendario, da: DateTime<Utc>, a: DateTime<Utc>) -> Result<Vec<EventoLetto>, ErroreGoogle>;
    pub fn non_lette(&self, accesso: &Segreto, e: Etichetta) -> Result<Option<u32>, ErroreGoogle>;       // None = campo assente
}
pub enum ErroreGoogle { ConcessioneScaduta, ClientRifiutato, AccessoScaduto, Negato, TroppeRichieste, Rete, Servizio(u16), Formato }

pub struct RispostaToken { pub accesso: Segreto, pub scade_fra: Option<u64>, pub refresh: Option<Segreto>, pub scope: Option<String>, pub id_token: Option<Segreto> }
pub struct CalendarioLetto { pub id: IdCalendario, pub nome: String }        // summaryOverride se c'è, altrimenti summary
pub struct EventoLetto { pub id: String, pub titolo: String, pub quando: QuandoLetto, pub link: Option<String> }
pub enum QuandoLetto { Ore { inizio: i64, fine: i64 }, Giorni { dal: NaiveDate, al: NaiveDate } }   // `al` escluso
```
`Debug` a mano su ogni tipo con contenuti: solo contatori e varianti. `eventi` esclude già `cancelled`, `declined` (self) e `workingLocation` (D13).

Valori: `ureq` configurato come `api_claude::client::agente`; tempo massimo 15 s; tetti 2 MB (eventi) e 64 KB (resto). Errori: 400 `invalid_grant` → `ConcessioneScaduta`; `invalid_client`/`unauthorized_client` → `ClientRifiutato`; 401 → `AccessoScaduto`; 429 e 403 con `reason` `rateLimitExceeded`/`userRateLimitExceeded` → `TroppeRichieste`; altro 403 → `Negato` («Google ha rifiutato la lettura: controlla che le API Calendar e Gmail siano attive nel progetto.»). Senza `expires_in` il token vale 5 min.

- [ ] **Step 1: test che falliscono** (col server finto su 127.0.0.1, copia di quello di `api-claude` che legge anche il corpo dei POST):
  - `sorgente_senza_scritture` (H3-6): `client.rs` ha una sola `.get(` e una sola `.post(`; nessuna delle parole vietate di `api-claude` a parte `.post(`; la POST accetta solo `Scambio`, `Rinnovo`, `Revoca`.
  - `solo_indirizzi_in_elenco` (H3-6): per ogni variante metodo, host e percorso esatti; id di calendario con `/`, `?`, `#`, `%2F`, `..`, `@`, U+202E → un solo segmento codificato, stesso host.
  - `richieste_esatte`: query di `Eventi` = `timeMin`, `timeMax` (RFC 3339 con `Z`), `singleEvents=true`, `orderBy=startTime`, `maxResults=50`, `maxAttendees=1`, `fields=nextPageToken,items(id,summary,start,end,status,eventType,htmlLink,attendees(self,responseStatus))`; `Calendari` con `minAccessRole=reader` e `fields=nextPageToken,items(id,summary,summaryOverride,selected,primary)`; `Etichetta` con `fields=threadsUnread`; token solo in `Authorization`, mai nell'indirizzo.
  - `senza_client_secret_il_campo_non_parte` (D2).
  - `redirect_non_seguito` (H3-8): 302 verso un secondo server finto → `Servizio(302)`, zero richieste al secondo.
  - `risposta_oltre_il_tetto` (H3-8): 65 KB di etichetta, 2 MB + 1 di eventi, con e senza `Content-Length` → `Formato`.
  - `json_ostile_senza_panico` (H3-8): vuoto, troncato, tipi sbagliati, annidato 10 000 volte, date `9999-99-99`, fine prima dell'inizio → errore o elemento scartato, gli altri restano.
  - `campo_assente_non_e_zero` (Review 5): senza `threadsUnread` → `Ok(None)`; `selected` assente → calendario escluso; `scope` assente → `None`.
  - `pagine_seguite_con_un_tetto` (D13): 3 pagine → tutti gli eventi; `nextPageToken` infinito → 4 richieste.
  - `errori_tradotti`: tabella qui sopra; `Display` senza corpo né indirizzo.
  - `debug_senza_segreti` (H3-5): `Debug` di `Chiamata`, `RispostaToken`, `Client`, `EventoLetto`, `CalendarioLetto` senza token, titoli, id.
  - `finto_solo_in_locale`: `https://…`, `http://localhost`, `http://127.0.0.1.evil.it:1`, `http://127.0.0.1` senza porta → errore.
- [ ] **Step 2: vederli fallire. Step 3: implementare. Step 4: cancello verde**, più `git diff Cargo.lock`: solo `api-google` e le sue voci.
- [ ] **Step 5: CHANGELOG e commit** `feat(api-google): client in elenco chiuso per Calendario ed etichette (H3, Task 2)`.

---

### Task 3: il collegamento (file del client, PKCE, ascoltatore)

**Files:** Create `crates/api-google/src/{collegamento.rs,file_client.rs}`; Modify `lib.rs`.

**Interfaces — Consumes:** `Chiamata::Scambio`, `ClientGoogle::token`, `Segreto`. **Produces:**
```rust
pub fn leggi_file_client(byte: &[u8]) -> Result<Client, ErroreFile>;      // ≤ 64 KB; ErroreFile { TroppoGrande, NonJson, NonDesktop, IdNonValido, NonDiGoogle }

pub struct Attesa { /* listener, state, verifier, client_id */ }           // Debug a mano
impl Attesa {
    pub fn apri(client_id: &str) -> Result<Attesa, ErroreCollegamento>;    // apre 127.0.0.1:0 e prepara i casuali
    pub fn indirizzo(&self) -> String;                                     // l'URL per il browser
    pub fn porta(&self) -> u16;
    pub fn aspetta(self, limiti: Limiti, ferma: &AtomicBool) -> Result<Codice, ErroreCollegamento>;  // consuma: alla fine l'ascoltatore è chiuso
}
pub struct Limiti { pub in_tutto: Duration, pub connessioni: u32, pub per_connessione: Duration, pub byte: usize }
impl Limiti { pub const VERI: Limiti /* 300 s, 20, 2 s, 8192 */ }
pub struct Codice { pub codice: Segreto, pub verifier: Segreto, pub porta: u16 }
pub enum ErroreCollegamento { Annullato, Rifiutato, Scaduto, TroppeConnessioni, Porta, Casuale }

pub fn collega(client: &Client, rete: &ClientGoogle, codice: Codice, adesso: i64) -> Result<Collegato, ErroreGoogle>;
pub struct Collegato { pub accesso: Accesso, pub refresh: Segreto, pub email: String, pub agenda: bool, pub mail: bool }
pub struct Accesso(/* Mutex<Option<(Segreto, i64)>> */);
impl Accesso {
    pub fn vuoto() -> Accesso;
    /// Il token se vale ancora 60 s; altrimenti `rinnova` (una volta).
    pub fn con<T>(&self, adesso: i64, rinnova: impl Fn() -> Result<RispostaToken, ErroreGoogle>, usa: impl Fn(&Segreto) -> Result<T, ErroreGoogle>) -> Result<T, ErroreGoogle>;  // 401 → un solo rinnovo, poi errore
}
```
Regole dell'ascoltatore: riga di richiesta esatta `GET /?… HTTP/1.1`; un solo `Host`, uguale a `127.0.0.1:<porta>`; `state` una sola volta e confrontato con `subtle`; solo dopo si guardano `error` e `code` (una volta, ≤ 2 KB). `error=access_denied` con state giusto → `Rifiutato` («Hai annullato il collegamento.»); un `error` senza state giusto è una richiesta estranea. Tutto il resto → 400 col corpo fisso, contato, e si continua. Pagine costanti con `Content-Security-Policy: default-src 'none'`, `Cache-Control: no-store`, `Referrer-Policy: no-referrer`, `X-Content-Type-Options: nosniff`, `Connection: close`.

`id_token`: tre parti, payload ≤ 16 KB; `iss` fra i due di Google, `aud` = client_id (o elenco che lo contiene, allora `azp` = client_id), `exp` > adesso − 60 s; poi `email`, ripulita e ≤ 254 caratteri. Non valido → `Formato`, e nulla si salva. Senza `refresh_token` → `Formato`.

- [ ] **Step 1: test che falliscono:**
  - `porta_aperta_prima_dell_indirizzo` (H3-1): `indirizzo()` contiene la porta e su quella porta si riesce già a connettersi; ascolta solo su 127.0.0.1.
  - `indirizzo_esatto`: tutti e solo i parametri di §4.5 punto 3, i cinque scope, `code_challenge` = S256 di un vettore noto (RFC 7636, appendice B), verifier di 64 caratteri ammessi, state di 32 byte; due `Attesa` diverse in tutto.
  - `scambio_senza_verifier_rifiutato` (H3-1): il server finto confronta S256(verifier) col challenge: senza, o con un altro → `ConcessioneScaduta`; con quello giusto → `Collegato`.
  - `state_sbagliato_continua_ad_aspettare` (H3-2): assente, diverso, doppio, di lunghezza diversa → 400; poi quello giusto riesce.
  - `secondo_callback_senza_ascoltatore` (H3-2): dopo il codice valido una nuova connessione è rifiutata.
  - `richieste_estranee_rifiutate` (H3-3): `Host` `localhost:<p>`, `evil.it`, porta diversa, assente, doppio; `POST`, `HEAD`, `/favicon.ico`, `/callback?…`, `http://…` assoluto; 9 KB; byte non UTF-8 → 400 o chiusura, e quella giusta dopo riesce.
  - `ascoltatore_scade_e_ha_un_tetto` (H3-3): con limiti corti → `Scaduto`; una connessione muta non blocca oltre `per_connessione`; oltre `connessioni` → `TroppeConnessioni`; `ferma` → `Annullato` entro 200 ms.
  - `pagina_di_ritorno_statica` (H3-4): `code`, `state` ed `error` con `<script>` → corpo identico byte per byte alla costante, CSP presente, nessun `<script`.
  - `file_del_client_manomesso` (H3-11): `web` al posto di `installed`; id `x.apps.googleusercontent.com.evil.it`; `auth_uri` o `token_uri` diversi o assenti; non JSON; 65 KB → l'errore giusto; senza `client_secret` → valido (D2).
  - `url_del_file_mai_usati` (H3-11): `Client` contiene solo id e secret; `indirizzo()` e lo scambio non cambiano con `redirect_uris` strani nel file.
  - `id_token_controllato`: `iss`, `aud`, `azp`, `exp` sbagliati, due parti, base64 rotto → `Formato`.
  - `permessi_tolti_nel_consenso` (D6): `scope` senza `gmail.labels` → `mail: false`; con uno solo dei due del Calendario → `agenda: false`; assente → tutti e due falsi; ordine e doppioni non contano.
  - `accesso_un_solo_rinnovo`: valido → nessun rinnovo; scaduto → uno; 401 → uno e poi l'errore; `ConcessioneScaduta` passa com'è.
- [ ] **Step 2: vederli fallire. Step 3: implementare. Step 4: cancello verde.**
- [ ] **Step 5: CHANGELOG e commit** `feat(api-google): collegamento OAuth con loopback e PKCE (H3, Task 3)`.

---

### Task 4: Impostazioni › Account Google

**Files:** Create `ponte/con_google.rs`, `sistema/scegli_file.rs`, `assets/icone/lucide/{calendar,mail}.svg`. Modify `casa-core/src/config.rs`; `finestra_impostazioni.rs`; `ui/impostazioni.slint`, `ui/icone.slint`; `pannello.rs` (icone `agenda`, `mail`); `attenzione.rs`, `pillola.rs` (`icona_fonte`), `moduli/registro.rs` (`nome`); `avvisi.rs`, `ponte/con_avvisi.rs`; `sistema/browser.rs`; `ponte.rs`, `main.rs`, `Cargo.toml` di `assistente`.

**Prima di tutto:** in `browser.rs` il lancio vero (`shell_execute` e il comando fuori da Windows) passa sotto `cfg(not(test))`; nei test, dopo `ammesso`, si risponde sempre `Err("nessun browser nei test")`.

**Interfaces — Consumes:** Task 1–3; `metti_voce_tipo`, `togli_voce`, `apri_al_punto`, `chiedi_impostazioni`, `apri_url`. **Produces:**
```rust
// casa-core: Config.google, chiave «google», ogni campo tollerante, `extra`; Debug a mano senza email
pub struct ConfigGoogle { pub client_id: String, pub collegato: bool, pub email: String, pub agenda: bool, pub mail: bool,
                          pub collegato_il: i64, pub avviso_min: u32 /* 10; fuori da 0/5/10/15 vale 10 */, pub extra: … }
// CHIAVI_SEGRETE: più «refreshToken», «clientSecret», «accessToken»; togli_segreti percorre anche ConfigGoogle

// finestra_impostazioni.rs
pub const SEZIONE_GOOGLE: i32 = 9;
pub const PUNTO_GOOGLE: Punto = Punto { sezione: SEZIONE_GOOGLE, campo: "collega-google" };

// attenzione.rs
pub enum Fonte { Casa, Pc, Claude, Google, Agenda, Mail, Prova }     // modulo(): «google», «agenda», «mail»
pub const ID_GOOGLE_RICOLLEGA: &str = "google.ricollega";

// sistema/scegli_file.rs
pub type ScegliFile = dyn Fn(Box<dyn FnOnce(Option<PathBuf>) + Send>);   // vero: IFileOpenDialog su thread STA suo, filtro *.json

// ponte/con_google.rs
pub enum LavoroGoogle { Collega { client: Client, attesa: Attesa, ferma: Arc<AtomicBool> }, Revoca { token: Segreto }, Leggi(Lettura) /* Task 5 */ }
pub enum EsitoGoogle { Collegato(Result<Collegato, FraseErrore>), Revocato(bool), Letto(EsitoLettura) /* Task 5 */ }
pub struct FraseErrore(pub &'static str);                                // solo frasi fisse
pub type AvviaLavoro = dyn Fn(u64 /* generazione */, LavoroGoogle);      // vero: thread «google» + invoke_from_event_loop
impl Ponte {
    pub fn google_usa(&self, cassaforte: Arc<dyn Cassaforte>, scegli: Box<ScegliFile>, avvia: Box<AvviaLavoro>);   // da main, solo Windows; dai test col finto
    pub fn google_file_scelto(&self, percorso: Option<PathBuf>);
    pub fn google_collega(&self);  pub fn google_annulla(&self);  pub fn google_scollega(&self);
    pub(crate) fn google_arrivato(&self, generazione: u64, esito: EsitoGoogle, ora: Instant);
    pub(super) fn google_da_ricollegare(&self, ora: Instant);            // voce, letture ferme; una sola volta finché non si ricollega
}
```
`avvisi.rs`: `disponibile()` non esclude più `GoogleRicollega`; `solo_windows()` comprende i tre tipi di H3 (Agenda e Mail si accendono coi Task 5 e 7). `modulo_degli_avvisi_presente`: «google» = `client_id` non vuoto. I test di H2 che contano righe e tipi spenti si aggiornano.

Testi della sezione: quelli di §4.5 più D6 e D9. Sotto, se collegato: «Avvisami prima di un impegno» con i quattro valori («All'inizio», «5 min», «10 min», «15 min»). Gli errori usano una riga sola con frasi fisse. Voce: attenzione, «Ricollega Google», dettaglio «L'accesso a Google è scaduto o è stato tolto.», destinazione «coda», pulsanti «Ricollega» (apre `PUNTO_GOOGLE`) e «Ho capito».

- [ ] **Step 1: test che falliscono:**
  - `config::test::google_tollerante_e_conservato`: tipi sbagliati → predefiniti, `extra` andata e ritorno, `avviso_min: 7` → 10; `configurazione_nuova_senza_chiavi_in_piu` aggiornato; `google_senza_chiavi_segrete`: `google.refreshToken` nel file sparisce al salvataggio; `debug_config_senza_email`.
  - `browser::test::nei_test_nessun_browser`: `apri("https://accounts.google.com/")` → l'errore fisso.
  - `con_google::test::collegamento_completo`: col finto, «Collega» apre **un** indirizzo di `accounts.google.com` dopo aver aperto la porta; arrivato `Collegato` → refresh in cassaforte, email e permessi in configurazione, sezione «Account  <email> · Agenda ✓ · Mail ✓», nessun token in configurazione né in `assistente.json` su disco.
  - `browser_che_non_parte`: `su_apri_url` in errore → l'attesa si ferma, frase «Non riesco ad aprire il browser.», niente in cassaforte.
  - `cassaforte_che_non_scrive`: errore al salvataggio → non collegato, si dice, e il token appena avuto si revoca.
  - `scollega_con_revoca_in_errore` (H3-12): cassaforte ed email vuote **prima** che parta la revoca; revoca fallita → la frase esatta di §4.5; riuscita → «Scollegato.»; client ancora presente (D3).
  - `scollega_durante_il_collegamento` (Review 2): «Annulla» o file nuovo a metà → `ferma` vero e un `Collegato` tardivo non scrive nulla e viene revocato.
  - `invalid_grant_chiede_di_ricollegare` (H3-13): una voce con tipo `GoogleRicollega`, una seconda volta nessun doppione né toast; «Ricollega» chiede la sezione 9; ricollegato → voce via. Lo stesso con cassaforte `Rotta` o vuota e `ClientRifiutato`.
  - `permesso_non_dato_si_dice` (D6): le due frasi.
  - `test_ui`: `sezione_google_si_vede_e_si_naviga`: con `con-focus` vero la voce «Account Google» è la 5 di 10 e Tab/↑/↓/Esc funzionano; falso → 8 voci come oggi; ruoli e nomi per Narrator di pulsanti e scelta dei minuti; testi interi entro la sezione. I test «scheda N di 9» si aggiornano.
  - `ogni_app_del_registro_ha_la_sua_icona`: anche `agenda` e `mail`.
- [ ] **Step 2: vederli fallire. Step 3: implementare**, comprese le due righe nei due aiutanti non protetti (Global Constraints). `scegli_file` vero non ha test: lo si dice nel rapporto e va nel test finale.
- [ ] **Step 4: cancello verde. Step 5: CHANGELOG e commit** `feat(impostazioni): Account Google, collega e scollega (H3, Task 4)`.

---

### Task 5: letture e modulo Agenda

**Files:** Create `moduli/agenda.rs`, `ponte/con_agenda.rs`. Modify `ponte/con_google.rs`, `moduli/mod.rs` (`AGENDA`: id `agenda`, nome «Agenda», breve «Agenda», pagina `true`; `disponibili()` D10), `moduli/modulo.rs` (`spegnibile`, `descrizione`), `avvisi.rs`, `ponte/con_avvisi.rs`, `ponte/con_moduli.rs` (`azione_modulo_alle`), `ponte.rs` (`azione`), `sistema/servizi.rs`, `main.rs`.

**Interfaces — Consumes:** Task 2–4; `Modulo`, `arma_sveglia_moduli`, `moduli_aggiorna`, `aggiorna_umore_a`. **Produces:**
```rust
// moduli/agenda.rs (pura). Il fuso entra come funzione: ora Unix → ora locale di QUELL'istante.
pub type Locale<'a> = &'a dyn Fn(i64) -> NaiveDateTime;
pub struct Evento { pub n: u32, pub chiave: Chiave, pub titolo: String, pub calendario: String, pub quando: QuandoLetto, link: Option<Url> }
pub struct Chiave { pub calendario: String, pub id: String, pub inizio: i64 }   // tutto il giorno: la mezzanotte locale di `dal`
pub struct Avviso { pub n: u32, pub chiave: Chiave, pub titolo: String, pub dettaglio: String, pub fino: i64 }   // `fino`: quando la voce si toglie
pub fn eventi_da(letti: Vec<(CalendarioLetto, Vec<EventoLetto>)>) -> Vec<Evento>;         // ripuliti, ordinati, ≤ 200, titolo ≤ 200 car.; vuoto → «(senza titolo)»
pub fn della_carta<'a>(e: &'a [Evento], adesso: i64, l: Locale) -> Option<&'a Evento>;     // D14
pub fn in_pillola<'a>(e: &'a [Evento], adesso: i64) -> Option<&'a Evento>;
pub fn avvisi_dovuti(e: &[Evento], gia: &HashSet<Chiave>, minuti: u32, adesso: i64) -> Vec<Avviso>;   // D16
pub fn prossimo_cambio(e: &[Evento], minuti: u32, adesso: i64, l: Locale) -> Option<i64>;  // avviso, inizio ± 10 min, fine, mezzanotte
pub fn riassunto(stato: &StatoGoogle, e: &[Evento], adesso: i64, l: Locale) -> Riassunto;
pub fn link_ammesso(s: &str) -> Option<Url>;    // https, host www.google.com o calendar.google.com, niente porta né utente, ≤ 2048

// ponte/con_google.rs
pub struct Lettura { pub agenda: Option<(DateTime<Utc>, DateTime<Utc>)>, pub mail: bool }
pub struct EsitoLettura { pub agenda: Option<Result<Vec<(CalendarioLetto, Vec<EventoLetto>)>, ErroreGoogle>>, pub mail: Option<LetturaMail> }   // None = non chiesta
pub enum LetturaMail { Saltata /* schermo bloccato: non è un errore */, Letta(Result<[Option<u32>; 4], ErroreGoogle>) /* ordine di Etichetta */ }
pub enum Passo { Agenda, MailAttivo, MailInattivo }
pub enum StatoGoogle { DaCollegare, NonAutorizzato, DaRicollegare, PrimaLettura, Buono { alle: i64 }, Fuori { alle: Option<i64>, errore: ErroreGoogle } }
pub fn scadenza(ultima: i64, errori: u32, passo: Passo) -> i64;        // D12, pura
impl Ponte {
    pub fn google_controlla(&self, inattivo: Option<Duration>);         // dal giro da 5 s
    pub(crate) fn google_controlla_alle(&self, unix: i64, ora: Instant, inattivo: Option<Duration>);
    pub fn google_leggi_adesso(&self, modulo: &str);                    // «Riprova»
}
fn finta(in_prova: bool, base: Option<String>, token: Option<String>) -> Option<(String, Segreto)>;   // come con_claude::api::finta; token «finta-…»
```
Variabili di prova: `ITSYHOME_GOOGLE_BASE`, `ITSYHOME_GOOGLE_TOKEN`. Con la finta il client è `finto(base)`, il token è quello dato e la cassaforte non si legge; base non valida → errore, mai Google. Solo con la finta attiva, `ITSYHOME_GOOGLE_PRESENTE=1` fa valere Paolo «presente e sbloccato» per le letture (serve alla misura del Task 8: le corse di H2 erano a schermo bloccato, e la Mail non leggerebbe nulla).

Carta: titolo e `sec` di §4.7. `DaCollegare` → `primo_avvio` con azione «Collega» (apre `PUNTO_GOOGLE`); `Fuori` → `r1` «Non raggiungo Google», dati vecchi ancora visibili, azione «Riprova». Attività: `modulo: "agenda"`, `nome` = titolo, `resto` = «15:00», `dal: None`. Voce: `Fonte::Agenda`, attenzione, destinazione «agenda» (fino al Task 6 «panoramica»), pulsanti «Apri» (solo se c'è un link ammesso) e «Ho capito». Con il modulo spento: eventi, voci e attività si svuotano e nessuna lettura parte.

- [ ] **Step 1: test che falliscono:**
  - `agenda::test::ora_legale_e_mezzanotte` (Review 3): col fuso finto di Roma, eventi il 28/03/2027 e il 31/10/2027 a cavallo del cambio, uno 23:30–00:30, uno di tutto il giorno di più giorni: ore, giorno ed etichette giuste («domani», «lun»).
  - `carta_per_ogni_caso`: ora, tutto il giorno, domani, vuota, iniziata da 9 e da 11 min; ogni `Riassunto` passa `controlla`; nessun conto alla rovescia.
  - `titoli_ostili_ripuliti` (H3-9): U+202E, controlli, a capo, 10 000 caratteri, solo invisibili → ripuliti, entro i limiti, mai vuoti.
  - `avviso_una_volta_sola` (D16): riletture, titolo cambiato, evento spostato (nuovo avviso), cancellato, avvio dentro la finestra, N = 0, tutto il giorno mai, due eventi alla stessa ora.
  - `debug_eventi_senza_contenuti` (H3-7).
  - `con_agenda::test::link_estraneo_non_si_apre` (H3-9): `http://`, `https://evil.it`, `https://www.google.com.evil.it`, `https://www.google.com@evil.it`, `https://www.google.com:8443`, `javascript:` → nessuna chiamata al browser finto e niente «Apri»; uno buono si apre una volta.
  - `nessun_file_con_titoli` (H3-7): dopo letture, avviso, salvataggio della configurazione e spegnimento, nessun file della cartella di prova contiene «Titolo segreto» né il nome del calendario.
  - `permesso_passa_con_agenda` (Review 1, §1.6): evento in pillola e avviso largo, arriva un permesso → `Mostra::Bloccante`, pulsanti del permesso, il toast del permesso parte; risolto → torna l'evento.
  - `con_google::test::letture_alla_scadenza` (D11, D12): 15 min; errori 1-2-4-8-15; apertura del pannello con ultima > 2 min; mai due lavori insieme; non collegato, non autorizzato o spento → zero lavori in un'ora di giri.
  - `ritorno_dalla_sospensione` (Review 3): salto di 3 ore → una lettura e l'avviso dovuto una volta; evento già iniziato → nessun avviso.
  - `scollega_a_lettura_in_corso` (Review 2): il risultato tardivo non rimette eventi, carta, voci né `Accesso`.
  - `finta_solo_in_prova` (Review 4): fuori dalla prova le variabili non contano; in prova letture della cassaforte = 0; base `https://…` → errore e nessuna richiesta; `ITSYHOME_GOOGLE_PRESENTE` senza la finta non cambia nulla.
  - Aggiornati: `interruttori_dei_moduli_spegnibili`, `spegnibili_solo_i_nuovi`, `dock_con_focus`, i conteggi di H2.
- [ ] **Step 2: vederli fallire. Step 3: implementare. Step 4: cancello verde.**
- [ ] **Step 5: CHANGELOG e commit** `feat(agenda): prossimo impegno in carta, pillola e avviso (H3, Task 5)`.

---

### Task 6: la pagina Agenda

**Files:** Create `ui/impianti/agenda.slint`, `moduli/pagina_agenda.rs`. Modify `ui/voci.slint`, `ui/pannello.slint`, `ponte/con_pagine.rs` (`vista_pagina`: «agenda» nel `match` chiuso), `ponte/con_agenda.rs`, `ponte/con_ricerca.rs` (risposta «prossimo impegno»), `test_ui.rs` (solo test nuovi).

`ui/impianti/elenco.slint` **non si tocca**: porta i permessi della Coda. L'Agenda ha un impianto suo, con `TestataPagina`, `StatoPagina` e righe proprie.

**Interfaces — Produces:**
```slint
// genere 0 = intestazione di giorno («VEN 18 DIC», alta 24), 1 = impegno (alta 32)
export struct RigaAgendaUi { genere: int, id: string, ora: string, titolo: string, calendario: string, in-corso: bool, apribile: bool, narratore: string, y: length }
export component ImpiantoAgenda { in property <[RigaAgendaUi]> righe; in property <int> fuoco-riga; in property <bool> con-fuoco; callback scelta(string); }
```
```rust
pub fn righe(e: &[Evento], adesso: i64, l: Locale) -> Vec<RigaAgenda>;     // evento di più giorni: una riga per ogni giorno mostrato
pub fn sintesi(stato: &StatoGoogle, e: &[Evento], adesso: i64, l: Locale) -> Sintesi;
pub fn stato(stato: &StatoGoogle, e: &[Evento], adesso: i64) -> StatoPagina;
```
Sintesi, stati e testi di §4.7; «1 impegno oggi», «Nessun impegno oggi · prossimo domani alle 09:00». «Apri Google Calendar» apre `https://calendar.google.com/calendar/?authuser=<email codificata>`. Fuori servizio con dati: le righe restano e la testata dice «Non raggiungo Google · 12 min fa» con «Riprova». Le righe finite oggi non ci sono. Tastiera come la Coda: ↑/↓ fra gli impegni (saltano le intestazioni), Invio apre, Tab esce, Esc come le altre pagine.

- [ ] **Step 1: test che falliscono:**
  - `pagina_agenda::test::righe_per_giorno`: lo schizzo di §4.7 riga per riga; `y` crescenti; 200 eventi; giorno senza eventi = nessuna intestazione.
  - `sintesi_e_stati`: tutti gli `StatoGoogle`, singolare e plurale.
  - `test_ui::pagina_agenda_tastiera_e_narrator`: ruoli, «N di M» che conta solo gli impegni, Invio sulla riga giusta, riga senza link non apribile, titolo lungo con ellissi senza coprire il calendario.
  - `test_ui::pagina_agenda_si_scorre`: la riga col fuoco resta visibile con 60 righe.
  - `con_agenda::test::permesso_copre_la_pagina_agenda` (Review 1): pagina aperta, arriva un permesso → si vede e si nega come nelle altre pagine; Invio da solo non consente; dopo, la pagina è com'era.
  - `test_ui::dock_con_agenda_nella_barra` (nota F6 della spec): 7 schede con «AGENDA» attiva, e con ognuna delle altre attiva, stanno nella barra senza toccare ricerca e volume.
  - `pagina_chiusa_svuota_i_modelli`; `righe_invariate_non_si_riscrivono` (rilettura uguale → zero scritture).
  - `ricerca_prossimo_impegno`: solo con dati buoni.
- [ ] **Step 2: vederli fallire. Step 3: implementare** (la destinazione delle voci passa ad «agenda»). **Step 4: cancello verde.**
- [ ] **Step 5: CHANGELOG e commit** `feat(agenda): la pagina degli impegni (H3, Task 6)`.

---

### Task 7: modulo Mail

**Files:** Create `moduli/mail.rs`, `ponte/con_mail.rs`, `sistema/schermo_bloccato.rs`. Modify `ponte/con_google.rs`, `moduli/mod.rs` (`MAIL`: id `mail`, nome «Mail», pagina `false`), `moduli/modulo.rs`, `avvisi.rs`, `ponte/con_avvisi.rs`, `ponte/con_moduli.rs` (`azione_modulo_alle`, `corpo_carta`), `ponte.rs`, `main.rs`.

**Interfaces — Produces:**
```rust
// moduli/mail.rs (pura)
#[derive(Clone, Copy, Default, PartialEq)] pub struct Numeri { pub inbox: Option<u32>, pub personal: Option<u32>, pub updates: Option<u32>, pub promotions: Option<u32> }
impl Numeri { pub fn da_leggere(&self) -> Option<u32>;  pub fn sorvegliato(&self) -> Option<u32>; }   // inbox · personal, o inbox se personal manca
pub struct Base(Option<u32>);
impl Base { pub fn letto(&mut self, n: Option<u32>, in_attesa: bool) -> CambioMail;  pub fn vista(&mut self, n: Option<u32>); }
pub enum CambioMail { Niente, Avvisa(u32), Togli }                         // D17
pub fn riassunto(stato: &StatoGoogle, n: &Numeri) -> Riassunto;
pub fn indirizzo_gmail(email: &str) -> String;                             // https://mail.google.com/mail/?authuser=<codificata>
// sistema/schermo_bloccato.rs
pub fn bloccato() -> bool;                                                 // solo Windows; errore = false
```
Passi: 2 min con inattività < 10 min, altrimenti 10 min. Il thread guarda prima `bloccato()`: se vero nessuna richiesta, esito «saltata», si riprova alla scadenza dopo (l'Agenda dello stesso giro si legge lo stesso). `sec` «Principale 2 · Aggiorn. 2 · Promo 1», zeri e campi assenti omessi. Voce: `Fonte::Mail`, informazione, destinazione «panoramica», «Apri Gmail» e «Archivia».

- [ ] **Step 1: test che falliscono:**
  - `mail::test::avviso_solo_quando_sale` (D17): sequenze `[4]`, `[4,4]`, `[4,7]` → 3, `[4,7,8]` → 3 poi 4, `[4,7,4]` → via, `[4,2,3]` → 1, `None` in mezzo non cambia la base, categorie che si spengono (personal assente) → base nuova senza avviso; singolare «1 nuova mail».
  - `mail_non_disponibile` (Review 5): tutto assente → «—», mai «Nessuna da leggere» né «0»; zero vero → «Nessuna da leggere».
  - `carta_e_limiti`: numeri fino a 99 999 dentro i limiti del contratto.
  - `indirizzo_con_email_ostile`: `a&b=c#d@x.it` resta un solo parametro.
  - `con_mail::test::passo_per_presenza`: 2 e 10 min; `bloccato` finto → zero richieste Mail, Agenda sì.
  - `apri_gmail_da_carta_corpo_e_voce`: tutti e tre aprono lo stesso indirizzo una volta; la voce sparisce e la base sale.
  - `avviso_secondo_le_regole`: tipo `MailNuove`, pillola 5 s, nessun toast di serie; durante il Focus non passa.
  - `scollegato_o_spento_si_svuota`: numeri e voce via.
  - `sorgenti_h3_senza_contenuti_nei_log` (H3-7, D20): nei file di H3 fuori dai test nessun `:?}` né `:#?}`, e nessun `eprintln!`/`println!` con `titolo`, `url`, `link`, `indirizzo`, `email`, `voce`, `evento`, `token`, `codice`, `corpo`; `dbg!` mai.
  - `avvisi::test`: i tre tipi di H3 disponibili solo su Windows; restano spenti quelli di H4 e H5.
- [ ] **Step 2: vederli fallire. Step 3: implementare**, senza lasciare `#[allow(dead_code)]` di H3. **Step 4: cancello verde.**
- [ ] **Step 5: CHANGELOG e commit** `feat(mail): quante mail da leggere, senza leggerle (H3, Task 7)`.

---

### Task 8: chiusura di H3

- [ ] **Step 1: revisione finale su Opus** di `BASE..HEAD` contro la spec (§1, §3.4–3.5, §4) e questo piano, con lente **OWASP ASVS 5.0 L2** (capitoli da https://github.com/OWASP/ASVS/tree/master/5.0/en, letti il 26/12/2026): V10 (OAuth e OIDC), V9 (token), V11 (crittografia), V12 (comunicazioni), V1 e V2 (codifica e validazione), V5 (file), V14 (protezione dei dati), V16 (log ed errori). Il revisore riceve la tabella delle minacce e verifica che ogni test esista e fallisca togliendo la difesa. **Una sola ondata di correzioni**, poi il cancello verde.
- [ ] **Step 2: misure** (§1.2, §4.10), build di rilascio in `target\agente`, isola di Paolo mai toccata.
  - Create `crates/api-google/examples/finto_google.rs`: fa da Google su 127.0.0.1 (3 calendari, 40 eventi, quattro etichette) e stampa solo metodo e percorso. Si avvia per primo e si ferma per PID proprio.
  - Tre varianti: BASE; H3 senza account; H3 collegato in prova (`ITSYHOME_ASSISTENTE_DIR` con `google.collegato` vero, `ITSYHOME_GOOGLE_BASE`, `ITSYHOME_GOOGLE_TOKEN=finta-misura`, `ITSYHOME_GOOGLE_PRESENTE=1`).
  - `tools/misura.ps1`: 4 giri da 3 corse di 60 s, ordine che ruota, medie dal secondo 10. Poi, per la terza variante, 2 corse da **10 min**, in cui la Mail legge ogni 2 min: il finto deve contare almeno 4 giri di Mail dopo il secondo 10, altrimenti la corsa non vale.
  - Soglia: RAM ≤ +0,2 MB, CPU ≤ 0,05 %. Oltre: prima si guarda se le radici TLS si rileggono a ogni giro (tenerle per il giro), poi si allunga il passo; si rimisura e si riporta. Il server finto non fa TLS: si scrive accanto ai numeri che il costo dell'handshake vero si vede solo al test finale.
- [ ] **Step 3: `docs/superpowers/test-finale-isola.md`, sezione H3:**
  - **Da provare** (guidato, nell'ordine): creare il progetto Google; **attivare Google Calendar API e Gmail API** (la spec non lo diceva); schermata di consenso esterna coi cinque scope; client «App desktop» e scarico del JSON; «Scegli il file del client…»; «Collega Google» con l'avviso «app non verificata»; pubblicare «in produzione» e ricollegare; annotare la data e ricontrollare dopo 7 giorni; numeri uguali a Gmail **anche per le categorie** (verifica 2); impegno creato, spostato, cancellato; avviso 10 min prima; sospensione e ritorno; una casella tolta nel consenso; Gmail e Calendar aperti sull'account giusto; Scollega e controllo su myaccount.google.com; CPU col Google vero.
  - **Da sapere:** cambio password o 6 mesi senza uso → «Ricollega Google»; il secret del client non è confidenziale per Google (H3-10); con Claude al lavoro la pillola mostra Claude, non l'impegno (D15).
  - **Da decidere:** la domanda 1 in testa al piano; ordine di Agenda e Mail (D10); minuti dell'avviso; precedenza in pillola (D15).
  - **Decisioni prese a nome di Paolo:** D1–D21 in una riga l'una e le scelte 1, 6, 7 di §10 della spec.
- [ ] **Step 4: CHANGELOG** «Changed (H3, chiusura: misure a riposo)» coi numeri, «Fixed (H3, revisione finale)» se serve. Pulire `target\agente`.
- [ ] **Step 5: commit** `docs: chiusura di H3, misure e test finale (H3, Task 8)`. `git status` pulito. Il push per la CI lo fa il coordinatore.
