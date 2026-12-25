//! Lo storico dei lavori di Claude Code (H1, Task 7; spec §2.6): tutto come funzioni pure, nessun
//! I/O e nessun ponte (il file, il thread di scrittura e la vista sono del Task 8).
//!
//! Un **lavoro** va da un `UserPromptSubmit` (o da una risposta dall'isola) allo `Stop`/`StopFailure`
//! della stessa sessione. In memoria restano solo i lavori in corso ([`Lavori`], ≤ 16); finito, un
//! lavoro entra in testa allo [`Storico`] (≤ 100 lavori, ≤ 400 giorni, il totale). Il file è in
//! chiaro per scelta di Paolo: prima di tenere la richiesta si nascondono le chiavi riconoscibili
//! ([`oscura`], D21) e poi la si taglia a 240 caratteri.
//!
//! Privacy (§1.5): `Lavoro`, `Storico` e `Lavori` hanno un `Debug` scritto a mano, con soli tipi e
//! conteggi: mai richiesta, progetto, nomi di file, sessioni o le chiavi sconosciute di `extra`.

use crate::{CampoDettaglioUi, RigaModuloUi, TonoModuloUi};
use casa_core::config::{lista_tollerante, o_predefinito, Extra};
use chrono::{DateTime, FixedOffset, NaiveDate, Timelike};
use claude_hook::evento::{TipoEvento, MASSIMO_FILE, MASSIMO_RICHIESTA};
use gestione_protocollo::testo_pulito;
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::{BTreeSet, HashMap};
use std::time::Instant;

/// Il formato del file che questa versione scrive; uno più alto non si legge né si scrive (D22).
pub const FORMATO: u32 = 1;
/// Gli ultimi lavori tenuti nel file.
pub const MASSIMO_LAVORI: usize = 100;
/// I giorni con almeno un lavoro tenuti nel file (per i giorni di fila).
pub const MASSIMO_GIORNI: usize = 400;
/// Oltre questo il file non si legge (H1-11).
pub const MASSIMO_BYTE: usize = 1024 * 1024;
/// I caratteri della richiesta tenuti, **dopo** l'oscuramento.
pub const TAGLIO_RICHIESTA: usize = 240;
/// I nomi di file di un lavoro, senza doppioni.
pub const MASSIMO_FILE_PER_LAVORO: usize = 20;
/// Il tetto del titolo di una sessione (`claude_hook::barra`, privato: 60 caratteri, l'ultimo è
/// «…» se tagliato). Un progetto lungo così può essere tagliato: l'oscuramento lo sa (SG1).
const TETTO_PROGETTO: usize = 60;
/// I lavori in corso, uno per sessione.
pub const MASSIMO_IN_CORSO: usize = 16;
/// Quanti caratteri dopo `MASSIMO_RICHIESTA` `oscura` può tenere per non spezzare un segreto
/// (giro 3: il taglio va al primo spazio o virgoletta entro questo margine).
const MARGINE_TAGLIO: usize = 128;
/// Ciò che prende il posto di un segreto.
pub const NASCOSTO: &str = "[nascosto]";
/// L'azione «Copia richiesta» del dettaglio di un lavoro (la consuma il Task 8).
pub const COPIA: &str = "storico.copia";

/// Il formato che si scrive nelle date dei giorni (`giorni`).
const FORMATO_GIORNO: &str = "%Y-%m-%d";

// ---------------------------------------------------------------------------------------------
// Oscuramento (D21): riconoscitori scritti a mano, solo per le forme note, senza `regex`.
// ---------------------------------------------------------------------------------------------

/// Una forma a prefisso: il prefisso (maiuscole contano), i caratteri che può avere dopo, quanti
/// ne servono almeno e se il prefisso da solo basta a nascondere un pezzo corto che arriva alla
/// fine di una richiesta tagliata (segreto tagliato a metà, D21).
struct Prefisso {
    testo: &'static str,
    classe: fn(char) -> bool,
    minimo: usize,
    specifico: bool,
}

fn base64url(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '-'
}

fn alfanumerico_o_trattino_basso(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn maiuscola_o_cifra(c: char) -> bool {
    c.is_ascii_uppercase() || c.is_ascii_digit()
}

fn alfanumerico_o_trattino(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '-'
}

/// Elenco chiuso. `sk-ant-` prima di `sk-`: se non basta come chiave di Anthropic, si prova come
/// chiave generica lunga. `sk-` da solo non è specifico (`sk-learn` non si nasconde mai).
const PREFISSI: &[Prefisso] = &[
    Prefisso { testo: "sk-ant-", classe: base64url, minimo: 20, specifico: true },
    Prefisso { testo: "github_pat_", classe: alfanumerico_o_trattino_basso, minimo: 20, specifico: true },
    Prefisso { testo: "ghp_", classe: alfanumerico_o_trattino_basso, minimo: 30, specifico: true },
    Prefisso { testo: "gho_", classe: alfanumerico_o_trattino_basso, minimo: 30, specifico: true },
    Prefisso { testo: "ghu_", classe: alfanumerico_o_trattino_basso, minimo: 30, specifico: true },
    Prefisso { testo: "ghs_", classe: alfanumerico_o_trattino_basso, minimo: 30, specifico: true },
    Prefisso { testo: "ghr_", classe: alfanumerico_o_trattino_basso, minimo: 30, specifico: true },
    Prefisso { testo: "AKIA", classe: maiuscola_o_cifra, minimo: 16, specifico: true },
    Prefisso { testo: "xoxa-", classe: alfanumerico_o_trattino, minimo: 10, specifico: true },
    Prefisso { testo: "xoxb-", classe: alfanumerico_o_trattino, minimo: 10, specifico: true },
    Prefisso { testo: "xoxp-", classe: alfanumerico_o_trattino, minimo: 10, specifico: true },
    Prefisso { testo: "AIza", classe: base64url, minimo: 35, specifico: true },
    Prefisso { testo: "sk-", classe: base64url, minimo: 32, specifico: false },
];

/// Le parole che annunciano un segreto quando le segue `=` o `:` (maiuscole indifferenti).
/// Valgono anche in fondo a un identificatore (`authToken`, `clientSecret`, `x-api-key`): decisione
/// del controllore prima della revisione del Task 7. `api-key` è la forma delle intestazioni HTTP.
const PAROLE_CHIAVE: &[&str] = &["password", "passwd", "token", "secret", "api_key", "api-key", "apikey"];

/// I caratteri che aprono e chiudono un valore tra virgolette.
fn virgoletta(c: char) -> bool {
    matches!(c, '"' | '\'' | '`')
}

/// `c[i..]` comincia con `s` (maiuscole contano).
fn comincia(c: &[char], i: usize, s: &str) -> bool {
    s.chars().enumerate().all(|(k, atteso)| c.get(i + k) == Some(&atteso))
}

/// `c[i..]` comincia con `s`, maiuscole indifferenti (`s` in minuscolo).
fn comincia_senza_maiuscole(c: &[char], i: usize, s: &str) -> bool {
    s.chars().enumerate().all(|(k, atteso)| c.get(i + k).is_some_and(|x| x.to_ascii_lowercase() == atteso))
}

/// Fin dove arrivano, da `i`, i caratteri della classe.
fn corsa(c: &[char], i: usize, classe: impl Fn(char) -> bool) -> usize {
    let mut j = i;
    while j < c.len() && classe(c[j]) {
        j += 1;
    }
    j
}

/// Una forma a prefisso che comincia in `i`: `(i, fine)` da nascondere.
fn forma_a_prefisso(c: &[char], i: usize, troncato: bool) -> Option<(usize, usize)> {
    for p in PREFISSI {
        if !comincia(c, i, p.testo) {
            continue;
        }
        let dopo = i + p.testo.chars().count();
        let fine = corsa(c, dopo, p.classe);
        if fine - dopo >= p.minimo || (troncato && p.specifico && fine == c.len()) {
            return Some((i, fine));
        }
    }
    None
}

/// Un JWT che comincia in `i`: `eyJ` e tre parti base64url di almeno 10 caratteri separate da un
/// punto. In una richiesta tagliata basta `eyJ…` seguito da un punto che arriva alla fine.
fn forma_jwt(c: &[char], i: usize, troncato: bool) -> Option<(usize, usize)> {
    if !comincia(c, i, "eyJ") {
        return None;
    }
    let mut parti = Vec::with_capacity(3);
    let mut j = i;
    loop {
        let fine = corsa(c, j, base64url);
        parti.push(fine - j);
        j = fine;
        if parti.len() == 3 || c.get(j) != Some(&'.') {
            break;
        }
        j += 1;
    }
    if parti.len() == 3 && parti.iter().all(|&n| n >= 10) {
        return Some((i, j));
    }
    // Almeno un punto visto e tutto il resto della richiesta fa parte del gettone.
    (troncato && parti.len() > 1 && j == c.len()).then_some((i, j))
}

/// Un'intestazione di blocco PEM che comincia in `j` (dopo `BEGIN ` o `END `): parole maiuscole fra
/// cui `KEY` (`RSA PRIVATE KEY`, `PGP PRIVATE KEY BLOCK`), poi `-----`. Dà dove finisce.
fn intestazione_chiave(c: &[char], j: usize) -> Option<usize> {
    let fine = corsa(c, j, |x| maiuscola_o_cifra(x) || x == ' ');
    let parole: String = c[j..fine].iter().collect();
    (parole.split(' ').any(|p| p == "KEY") && comincia(c, fine, "-----")).then_some(fine + 5)
}

/// Un blocco `-----BEGIN … KEY-----` che comincia in `i`: fino a `-----END … KEY-----` o alla fine
/// del testo. In una richiesta tagliata basta l'intestazione interrotta dalla fine.
fn forma_pem(c: &[char], i: usize, troncato: bool) -> Option<(usize, usize)> {
    const INIZIO: &str = "-----BEGIN ";
    const FINE: &str = "-----END ";
    if !comincia(c, i, INIZIO) {
        return None;
    }
    let dopo = i + INIZIO.len();
    let Some(testata) = intestazione_chiave(c, dopo) else {
        // L'intestazione tagliata: parole maiuscole fino alla fine, o seguite da meno di cinque
        // trattini che arrivano alla fine.
        let parole = corsa(c, dopo, |x| maiuscola_o_cifra(x) || x == ' ');
        let trattini = corsa(c, parole, |x| x == '-');
        return (troncato && trattini == c.len() && trattini - parole < 5).then_some((i, c.len()));
    };
    let mut k = testata;
    while k < c.len() {
        if comincia(c, k, FINE) {
            // Una chiusura storta non ferma nulla: si nasconde fino alla fine.
            return Some((i, intestazione_chiave(c, k + FINE.len()).unwrap_or(c.len())));
        }
        k += 1;
    }
    Some((i, c.len()))
}

/// Gli schemi di autenticazione: dopo uno di questi (e uno spazio) il segreto è la parola che segue.
const SCHEMI: &[&str] = &["bearer", "basic", "token"];

/// L'intestazione che conta come parola chiave solo se il suo valore comincia con uno schema.
const AUTORIZZAZIONE: &str = "authorization";

/// I caratteri di un operatore fra la chiave e il valore: se ne prende la corsa intera (`=`, `==`,
/// `===`, `=>`, `:=`, `:`), che deve avere `=` o `:` e mai `::`. Un `!` vale solo in testa e
/// seguito da `=` (`!=`, `!==`); altrove fa parte del valore (`password:!hunter2`).
fn carattere_di_operatore(x: char) -> bool {
    matches!(x, '=' | ':' | '>')
}

fn carattere_di_nome(x: char) -> bool {
    x.is_alphanumeric() || x == '_' || x == '-'
}

/// Come finisce un valore.
enum Chiusura {
    /// Fra virgolette: alla virgoletta che chiude, saltando il carattere dopo `\`.
    Virgoletta(char),
    /// Fra virgolette precedute da `\` (`\"ab cd\"`, JSON dentro una stringa): al `\"` che chiude.
    Escape(char),
    /// Senza virgolette: allo spazio o alla virgoletta aperta prima della chiave, saltando il
    /// carattere dopo `\`.
    Libera(Option<char>),
}

/// Fin dove arriva un valore che comincia in `j`.
fn fine_del_valore(c: &[char], j: usize, chiusura: Chiusura) -> usize {
    let mut f = j;
    match chiusura {
        Chiusura::Virgoletta(q) => {
            while f < c.len() && c[f] != q {
                f += if c[f] == '\\' { 2 } else { 1 };
            }
        }
        // Conta l'intera corsa di barre prima della virgoletta: per un livello di annidamento la
        // chiusura ha una corsa ≡ 1 (mod 4) (`\"`, `\\\\\"`: le barre prima dell'ultima sono
        // contenuto); una virgoletta interna ≡ 3 (mod 4) (`\\\"`) si salta con la sua corsa.
        Chiusura::Escape(q) => {
            while f < c.len() {
                if c[f] != '\\' {
                    f += 1;
                    continue;
                }
                let corsa_barre = corsa(c, f, |x| x == '\\') - f;
                let dopo = f + corsa_barre;
                if c.get(dopo) == Some(&q) && corsa_barre % 4 == 1 {
                    f = dopo - 1;
                    break;
                }
                f = if c.get(dopo) == Some(&q) { dopo + 1 } else { dopo };
            }
        }
        Chiusura::Libera(aperta) => {
            while f < c.len() && !c[f].is_whitespace() && Some(c[f]) != aperta {
                f += if c[f] == '\\' { 2 } else { 1 };
            }
        }
    }
    f.min(c.len())
}

/// Il seguito della parola chiave nel nome, da `j`: unito da `_`/`-` (`secret_key`), da una cifra
/// (`password2`) o in camelCase (`secretAccessKey`, `myTokenCount`); il plurale (`api_keys`,
/// `secrets`) se il nome finisce lì. Con la parola scritta in maiuscolo (`maiuscola`) basta una
/// maiuscola attaccata (`SECRETKEY`, `APIKEYID`; anche `TOKENIZER`, accettato). Le minuscole non
/// sono un seguito: `tokenizer`, `secretary`, `secretkey`.
fn fine_del_nome(c: &[char], j: usize, maiuscola: bool) -> usize {
    let Some(&x) = c.get(j) else { return j };
    let camel = x.is_uppercase() && j > 0 && (maiuscola || c[j - 1].is_lowercase());
    if x == '_' || x == '-' || x.is_ascii_digit() || camel {
        corsa(c, j, carattere_di_nome)
    } else if x.eq_ignore_ascii_case(&'s') && !c.get(j + 1).is_some_and(|&y| carattere_di_nome(y)) {
        j + 1
    } else {
        j
    }
}

/// `password=…`, `API_KEY: …`, `db_password = …`, `token => …`, `Authorization: Bearer …` che
/// comincia in `i`: si nasconde il solo valore. Dopo la parola può esserci un seguito
/// ([`fine_del_nome`]) e una virgoletta che chiude la chiave (anche `\"`); poi l'operatore intero
/// (`Token::new` non è un valore) e gli spazi. Il valore: fra virgolette, fra `\"`, o libero
/// ([`Chiusura`]); dopo uno schema (`Bearer`, `Basic`, `Token`) il segreto è ciò che segue lo
/// schema, anche fra virgolette. Se dove comincia il valore c'è una forma strutturata (blocco PEM,
/// JWT, prefisso noto), vale la fine più lunga: il corpo di una chiave PEM non resta in chiaro.
fn forma_parola_chiave(c: &[char], i: usize, troncato: bool) -> Option<(usize, usize)> {
    let autorizzazione = comincia_senza_maiuscole(c, i, AUTORIZZAZIONE);
    let lunghezza = if autorizzazione {
        AUTORIZZAZIONE.len()
    } else {
        PAROLE_CHIAVE.iter().find(|p| comincia_senza_maiuscole(c, i, p))?.len()
    };
    // La virgoletta aperta prima del nome che contiene la parola (`"access_token"`, `'token=…'`).
    let mut k = i;
    while k > 0 && carattere_di_nome(c[k - 1]) {
        k -= 1;
    }
    let mut aperta = k.checked_sub(1).map(|k| c[k]).filter(|&x| virgoletta(x));
    let maiuscola = c[i..i + lunghezza].iter().all(|x| !x.is_lowercase());
    let mut j = fine_del_nome(c, i + lunghezza, maiuscola);
    // Enfasi Markdown (`**Password**:`) e spazi fra la parola e l'operatore.
    j = corsa(c, j, enfasi_o_spazio);
    // La chiave fra virgolette (`{"password": "…"}`, `'api_key':'…'`, `{\"password\":…`): la
    // virgoletta si chiude qui.
    let salto = match (c.get(j), c.get(j + 1)) {
        (Some(&x), _) if virgoletta(x) => Some((x, 1)),
        (Some('\\'), Some(&x)) if virgoletta(x) => Some((x, 2)),
        _ => None,
    };
    if let Some((x, n)) = salto {
        if aperta == Some(x) {
            aperta = None;
        }
        j += n;
    }
    j = corsa(c, j, enfasi_o_spazio);
    let inizio_op = if c.get(j) == Some(&'!') && c.get(j + 1) == Some(&'=') { j + 1 } else { j };
    let fine_operatore = corsa(c, inizio_op, carattere_di_operatore);
    let operatore = &c[inizio_op..fine_operatore];
    let doppi_punti = operatore.windows(2).any(|w| w == [':', ':']);
    let valido = operatore.contains(&'=') || operatore.contains(&':');
    if !valido || doppi_punti {
        return None;
    }
    j = corsa(c, fine_operatore, enfasi_o_spazio);
    valore_da(c, j, aperta, troncato, autorizzazione)
}

/// Il valore segreto che comincia in `j` (dopo l'operatore di una parola chiave o dopo un'opzione
/// della riga di comando): fra virgolette, fra `\"` o libero ([`Chiusura`]); dopo uno schema
/// (`Bearer`, `Basic`, `Token`) il segreto è ciò che segue lo schema, anche fra virgolette; senza
/// schema e con `solo_schema` (l'intestazione `Authorization`) nulla. Se dentro il valore comincia
/// una forma strutturata (blocco PEM, JWT, prefisso noto), vale la fine più lunga.
fn valore_da(c: &[char], j: usize, aperta: Option<char>, troncato: bool, solo_schema: bool) -> Option<(usize, usize)> {
    let (mut inizio, mut chiusura) = apertura(c, j, aperta);
    // Uno schema seguito da uno spazio, anche dentro le virgolette: il segreto è ciò che segue
    // (e se lì si apre una virgoletta, il valore è fra quelle: `Bearer "abc def"`).
    let schema = SCHEMI
        .iter()
        .find(|s| comincia_senza_maiuscole(c, inizio, s) && c.get(inizio + s.len()) == Some(&' '));
    match schema {
        Some(s) => {
            inizio = corsa(c, inizio + s.len(), |x| x == ' ');
            if matches!(chiusura, Chiusura::Libera(_)) {
                (inizio, chiusura) = apertura(c, inizio, aperta);
            }
        }
        None if solo_schema => return None,
        None => {}
    }
    // Le forme strutturate in ogni punto del valore (`b"-----BEGIN …`, `["eyJ…`): la fine più
    // lontana vince, così il corpo di una chiave non resta in chiaro.
    let mut fine = fine_del_valore(c, inizio, chiusura);
    let mut p = inizio;
    while p < fine {
        let strutturata = [forma_pem(c, p, troncato), forma_jwt(c, p, troncato), forma_a_prefisso(c, p, troncato)]
            .into_iter()
            .flatten()
            .map(|(_, a)| a)
            .max();
        fine = fine.max(strutturata.unwrap_or(0));
        p += 1;
    }
    (fine > inizio).then_some((inizio, fine))
}

/// Un URL con le credenziali (H1-bis, forma 1): in `i` comincia `://` dopo uno schema qualunque
/// (`https`, `postgres`, `mongodb+srv`…). La userinfo va fino all'ultimo `@` prima di `/`, `?`, `#`
/// o di uno spazio; la password è ciò che segue il suo primo `:`, e si nasconde lei sola (utente e
/// host restano). Senza `:` o con la password vuota nulla cambia. In una richiesta tagliata che
/// finisce dentro la userinfo, dopo il `:` e senza `@`, si nasconde il pezzo finale (anche se
/// fosse una porta: non si distingue).
///
/// Revisione SG-c: una password può contenere `/`, `?` o `#`. Se nell'autorità non c'è `@` e dopo
/// il suo primo `:` non viene una porta (sole cifre fino a `/`, `?`, `#` o allo spazio), la `@` si
/// cerca fino allo spazio o a una virgoletta, attraverso `/`, `?` e `#`. Dopo una porta no:
/// `http://ha.lan:8123/x?y=a@b` resta com'è.
fn forma_url_con_credenziali(c: &[char], i: usize, troncato: bool) -> Option<(usize, usize)> {
    if !comincia(c, i, "://") || !i.checked_sub(1).is_some_and(|k| c[k].is_ascii_alphanumeric()) {
        return None;
    }
    let inizio = i + 3;
    let mut fine = corsa(c, inizio, |x| !matches!(x, '/' | '?' | '#') && !x.is_whitespace());
    let primo_due_punti = c[inizio..fine].iter().position(|&x| x == ':').map(|k| inizio + k);
    let senza_chiocciola = !c[inizio..fine].contains(&'@');
    if let Some(p) = primo_due_punti.filter(|_| senza_chiocciola) {
        let porta = fine > p + 1 && c[p + 1..fine].iter().all(char::is_ascii_digit);
        if !porta {
            // Fino allo spazio o a una virgoletta; anche al prossimo `://` (una password non lo
            // contiene), così la ricerca resta lineare su un testo pieno di `x://a:/`.
            // Giro 1, SG-f (2): il massimo con la fine dell'autorità, così un testo tagliato con
            // una virgoletta nell'autorità non si nasconde meno di prima.
            let mut f = inizio;
            while f < c.len() && !c[f].is_whitespace() && !virgoletta(c[f]) && !comincia(c, f, "://") {
                f += 1;
            }
            fine = fine.max(f);
        }
    }
    let chiocciola = c[inizio..fine].iter().rposition(|&x| x == '@').map(|k| inizio + k);
    let fine_password = match chiocciola {
        Some(a) => a,
        None if troncato && fine == c.len() => fine,
        None => return None,
    };
    let due_punti = inizio + c[inizio..fine_password].iter().position(|&x| x == ':')?;
    (fine_password > due_punti + 1).then_some((due_punti + 1, fine_password))
}

/// Le opzioni della riga di comando che annunciano un segreto (H1-bis, forma 2; maiuscole
/// indifferenti). `-p` no: troppo ambiguo.
const OPZIONI: &[&str] = &[
    "--password", "--passwd", "--pass", "--token", "--secret", "--api-key", "--apikey", "--access-token",
    "--auth-token", "--client-secret",
];

/// Un'opzione segreta che comincia in `i` (`--token abc`, `--password "a b"`, `--pass=abc`): il
/// nome finisce lì (`--token-file`, `--passphrase` no). Se una parola chiave del nome ha un suo
/// operatore (`--token=x`, `--password = x`, `--access-token: x`) vince [`forma_parola_chiave`]
/// (revisione SG-a): qui si torna `None` e il giro di [`oscura`] la trova più avanti. Altrimenti,
/// dopo uno o più spazi (o un operatore, per `--pass`, che non è una parola chiave) il valore si
/// legge con [`valore_da`], come dopo una parola chiave: lo schema si salta, le forme strutturate
/// allungano la fine. Nulla senza valore (l'opzione in fondo al testo) o se il valore è un'altra
/// opzione (`--password --verbose`).
fn forma_opzione(c: &[char], i: usize, troncato: bool) -> Option<(usize, usize)> {
    let lunghezza = OPZIONI
        .iter()
        .find(|o| comincia_senza_maiuscole(c, i, o) && !c.get(i + o.len()).is_some_and(|&x| carattere_di_nome(x)))?
        .len();
    let dopo = i + lunghezza;
    if (i + 2..dopo).any(|k| forma_parola_chiave(c, k, troncato).is_some()) {
        return None;
    }
    let spazio = |x: char| x == ' ' || x == '\t';
    let mut j = corsa(c, dopo, spazio);
    let fine_operatore = corsa(c, j, |x| matches!(x, '=' | ':'));
    if fine_operatore > j {
        j = corsa(c, fine_operatore, spazio);
    } else if j == dopo {
        return None;
    }
    if comincia(c, j, "--") {
        return None;
    }
    valore_da(c, j, None, troncato, false)
}

/// L'alfabeto di un gettone dopo uno schema (RFC 6750 `b64token`: lettere, cifre, `-._~+/=`).
fn carattere_di_gettone(x: char) -> bool {
    x.is_ascii_alphanumeric() || matches!(x, '-' | '.' | '_' | '~' | '+' | '/' | '=')
}

/// Un gettone `c[inizio..fine]` ha l'aria di un segreto e non di una parola: una cifra, un `+`,
/// il riempimento base64 finale, oppure almeno due «gobbe» (minuscola seguita da maiuscola, come
/// in base64: `dXNlcjpwYXNz`). Così restano in chiaro le parole (`authentication`, `BASIC`,
/// `TypeScript`), i percorsi (`src/storico.rs`) e gli assegnamenti (`abc=defgh`).
///
/// Il riempimento (SG-b, giro 1 SG-e): `=` solo in fondo, dopo un corpo. `==` conta sempre; un `=`
/// solo seguito da una virgoletta è un'assegnazione (`password="…"`), a meno che la virgoletta
/// chiuda `aperta`, quella aperta subito prima dello schema (`'Basic YWxhZGRpbmc='`).
fn ha_segno_di_gettone(c: &[char], inizio: usize, fine: usize, aperta: Option<char>) -> bool {
    let g = &c[inizio..fine];
    let gobbe = g.windows(2).filter(|w| w[0].is_ascii_lowercase() && w[1].is_ascii_uppercase()).count();
    let uguali = g.iter().rev().take_while(|&&x| x == '=').count();
    let dopo = c.get(fine).copied();
    let assegnazione = dopo.is_some_and(virgoletta) && dopo != aperta;
    let riempimento = uguali > 0 && uguali < g.len() && (uguali >= 2 || !assegnazione);
    gobbe >= 2 || riempimento || g.iter().any(|&x| x.is_ascii_digit() || x == '+')
}

/// Lo schema da solo (H1-bis, forma 3): `Bearer`, `Basic` o `Token` (maiuscole indifferenti) con
/// un confine prima, uno o più spazi e un gettone di almeno 8 caratteri dell'alfabeto, seguito da
/// un confine (non da una lettera: `Token accessibilità`) e con un segno di gettone
/// ([`ha_segno_di_gettone`]). In una richiesta tagliata il gettone che arriva alla fine si
/// nasconde anche corto: dopo `Bearer` sempre, dopo `Basic` e `Token` se ha un segno di gettone
/// (`il token d` resta). Se dentro il gettone comincia una forma che va più lontano (una parola
/// chiave, un blocco PEM…), vince la sua fine: lo decide [`oscura`] (giro 1, R1 e SG-d).
fn forma_schema(c: &[char], i: usize, troncato: bool) -> Option<(usize, usize)> {
    let schema = SCHEMI.iter().find(|s| comincia_senza_maiuscole(c, i, s))?;
    let dopo = i + schema.len();
    if c.get(dopo) != Some(&' ') {
        return None;
    }
    let inizio = corsa(c, dopo, |x| x == ' ');
    let fine = corsa(c, inizio, carattere_di_gettone);
    if fine == inizio || c.get(fine).is_some_and(|x| x.is_alphanumeric()) {
        return None;
    }
    let aperta = i.checked_sub(1).map(|k| c[k]).filter(|&x| virgoletta(x));
    let segno = ha_segno_di_gettone(c, inizio, fine, aperta);
    let intero = fine - inizio >= 8 && segno;
    let tagliato = troncato && fine == c.len() && (*schema == "bearer" || segno);
    (intero || tagliato).then_some((inizio, fine))
}

/// Spazi ed enfasi Markdown (`*`, `_`) fra parola, operatore e valore.
fn enfasi_o_spazio(x: char) -> bool {
    matches!(x, ' ' | '*' | '_')
}

/// Come comincia un valore in `j`: fra virgolette, fra `\"` o libero.
fn apertura(c: &[char], j: usize, aperta: Option<char>) -> (usize, Chiusura) {
    match (c.get(j), c.get(j + 1)) {
        (Some(&q), _) if virgoletta(q) => (j + 1, Chiusura::Virgoletta(q)),
        (Some('\\'), Some(&q)) if virgoletta(q) => (j + 2, Chiusura::Escape(q)),
        _ => (j, Chiusura::Libera(aperta)),
    }
}

/// Il pezzo da nascondere `(da, a)` trovato da una forma, se c'è.
type Pezzo = Option<(usize, usize)>;

/// Una forma: testo, posizione, `troncato`.
type Riconoscitore = fn(&[char], usize, bool) -> Pezzo;

/// Le forme che cominciano in `i`, nell'ordine in cui contano: la prima decide dove comincia il
/// pezzo nascosto. Le parole chiave valgono anche in fondo a un identificatore (`authToken=`,
/// `myPassword=`, `X-Auth-Token:`): conta che dopo vengano `=` o `:`. Le forme a prefisso, le
/// opzioni e lo schema vogliono il confine. L'URL con le credenziali comincia a `://`, dentro la
/// parola dello schema. Lo schema da solo viene dopo la parola chiave: `token =abc` resta la forma
/// con l'operatore.
fn forme_in(c: &[char], i: usize, troncato: bool) -> [Pezzo; 7] {
    let confine = i == 0 || !c[i - 1].is_alphanumeric();
    let se_confine = |f: Riconoscitore| if confine { f(c, i, troncato) } else { None };
    [
        se_confine(forma_pem),
        se_confine(forma_jwt),
        se_confine(forma_a_prefisso),
        se_confine(forma_opzione),
        forma_url_con_credenziali(c, i, troncato),
        forma_parola_chiave(c, i, troncato),
        se_confine(forma_schema),
    ]
}

/// Il testo con le sequenze che sembrano chiavi sostituite da [`NASCOSTO`] (D21, spec §2.6). Solo
/// forme note, ognuna con un confine prima (inizio del testo o un carattere non alfanumerico):
/// `sk-ant-` + ≥ 20; `sk-` + ≥ 32 di `[A-Za-z0-9_-]`; `ghp_`, `gho_`, `ghu_`, `ghs_`, `ghr_` + ≥ 30;
/// `github_pat_` + ≥ 20; `AKIA` + 16 `[A-Z0-9]`; `xoxa-`, `xoxb-`, `xoxp-` + ≥ 10; `AIza` + 35;
/// JWT `eyJ` con tre parti ≥ 10 separate da `.`; i blocchi `-----BEGIN … KEY-----` fino a `-----END
/// … KEY-----` o alla fine; il valore dopo `password`, `passwd`, `token`, `secret`, `api_key`,
/// `apikey` (e `api-key`) seguiti da `=` o `:`, queste anche in fondo a un identificatore
/// (`authToken=`, `X-Auth-Token:`), senza confine prima. Da H1-bis anche la password di un URL
/// con le credenziali (`schema://utente:password@host`, [`forma_url_con_credenziali`]), il valore
/// dopo le opzioni segrete della riga di comando (`--token abc`, [`OPZIONI`]) e il gettone dopo
/// `Bearer`, `Basic` o `Token` senza `Authorization` davanti ([`forma_schema`]). Niente regole generiche sulle sequenze lunghe: percorsi, hash dei
/// commit, UUID e indirizzi restano in chiaro (Paolo ha scelto il chiaro).
///
/// `troncato`: la richiesta è arrivata tagliata a `MASSIMO_RICHIESTA` caratteri; allora un prefisso
/// specifico che arriva alla fine si nasconde anche se è più corto del minimo (segreto a metà).
/// Un testo più lungo di `MASSIMO_RICHIESTA` caratteri esce tagliato (giro 2, N2): al primo spazio
/// o virgoletta dopo il 400, entro [`MARGINE_TAGLIO`] caratteri, così un segreto a cavallo non si
/// spezza; senza un confine nel margine, a 400 + margine e come `troncato` (giro 3).
pub fn oscura(testo: &str, troncato: bool) -> String {
    // Giro 2 (N2): al più `MASSIMO_RICHIESTA` caratteri, il resto non si tiene comunque (se ne
    // salvano 240): il costo resta piccolo anche per un testo di 5000 caratteri incollato nella
    // casella, sul thread dell'interfaccia. Tagliato qui, il testo vale come `troncato`.
    // Giro 3 (N4, SG-g): il taglio non spezza un segreto a cavallo del 400. Va al primo spazio o
    // virgoletta dopo il 400 (o alla fine del testo), entro `MARGINE_TAGLIO` caratteri: lì il
    // segreto è intero. Senza un confine nel margine si taglia a 400 + margine, come tagliato.
    let mut c: Vec<char> = testo.chars().take(MASSIMO_RICHIESTA + MARGINE_TAGLIO + 1).collect();
    let mut troncato = troncato;
    if c.len() > MASSIMO_RICHIESTA {
        let confine = (MASSIMO_RICHIESTA..c.len().min(MASSIMO_RICHIESTA + MARGINE_TAGLIO + 1))
            .find(|&k| c[k].is_whitespace() || virgoletta(c[k]));
        match confine {
            Some(k) => c.truncate(k),
            None if c.len() <= MASSIMO_RICHIESTA + MARGINE_TAGLIO => {}
            None => {
                c.truncate(MASSIMO_RICHIESTA + MARGINE_TAGLIO);
                troncato = true;
            }
        }
    }
    let mut fuori = String::with_capacity(testo.len().min(4 * MASSIMO_RICHIESTA));
    let mut i = 0;
    while i < c.len() {
        match forme_in(&c, i, troncato).into_iter().flatten().next() {
            Some((prima_da, prima_fine)) => {
                // Giro 1 (R1, SG-d): fra le forme che cominciano qui o dentro il pezzo da
                // nascondere vince la fine più lontana, così una forma nuova che parte a sinistra
                // (uno schema, un'opzione) non taglia una forma più lunga (un blocco PEM, una
                // parola chiave col suo valore). Giro 2 (N1): e l'inizio più vicino, così una forma
                // che decide un inizio più avanti (l'URL, dalla password) non lascia in chiaro una
                // forma che comincia prima (un gettone usato come nome utente).
                let (mut da, mut a) = (prima_da, prima_fine);
                let mut p = i;
                while p < a {
                    for (inizio, fine) in forme_in(&c, p, troncato).into_iter().flatten() {
                        da = da.min(inizio);
                        a = a.max(fine);
                    }
                    p += 1;
                }
                fuori.extend(&c[i..da]);
                fuori.push_str(NASCOSTO);
                i = a;
            }
            None => {
                fuori.push(c[i]);
                i += 1;
            }
        }
    }
    fuori
}

// ---------------------------------------------------------------------------------------------
// Il file `storico-claude.json` (spec §2.6): chiavi come nella spec, campi sconosciuti conservati.
// ---------------------------------------------------------------------------------------------

/// Com'è finito un lavoro.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Esito {
    Fatto,
    Domanda,
    Errore,
}

impl Esito {
    /// L'esito dall'evento che chiude il lavoro: `StopFailure` → errore; `Stop` con `domanda` →
    /// domanda; `Stop` → fatto. Ogni altro evento non chiude nulla.
    pub fn da_evento(tipo: TipoEvento, domanda: bool) -> Option<Esito> {
        match tipo {
            TipoEvento::StopFailure => Some(Esito::Errore),
            TipoEvento::Stop if domanda => Some(Esito::Domanda),
            TipoEvento::Stop => Some(Esito::Fatto),
            _ => None,
        }
    }

    /// La parola, in minuscolo come nel file e per Narrator.
    fn parola(self) -> &'static str {
        match self {
            Esito::Fatto => "fatto",
            Esito::Domanda => "domanda",
            Esito::Errore => "errore",
        }
    }

    /// La capsula del dettaglio.
    fn capsula(self) -> &'static str {
        match self {
            Esito::Fatto => "Fatto",
            Esito::Domanda => "Domanda",
            Esito::Errore => "Errore",
        }
    }

    /// Il segno del vocabolario degli stati (ridisegno §5.3): mai solo colore.
    fn segno(self) -> &'static str {
        match self {
            Esito::Fatto => "^^",
            Esito::Domanda => "?",
            Esito::Errore => "!",
        }
    }

    fn tono(self) -> TonoModuloUi {
        match self {
            Esito::Fatto => TonoModuloUi::Fatto,
            Esito::Domanda => TonoModuloUi::Guarda,
            Esito::Errore => TonoModuloUi::Errore,
        }
    }
}

/// `fine` si accetta solo se è una data RFC 3339: un lavoro con una data storta si scarta intero
/// (come un `esito` o una `durata_s` storti), gli altri restano.
fn data_valida<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    let s = String::deserialize(d)?;
    DateTime::parse_from_rfc3339(&s).map_err(serde::de::Error::custom)?;
    Ok(s)
}

/// Un lavoro finito. `fine` col fuso locale di allora (il giorno del lavoro è quello di `fine`,
/// D25); `progetto` il nome visto della sessione; `richiesta` già oscurata e tagliata; `file` i soli
/// nomi. Nessun `session_id`, nessun percorso.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Lavoro {
    #[serde(deserialize_with = "data_valida")]
    pub fine: String,
    pub durata_s: u64,
    pub progetto: String,
    pub esito: Esito,
    pub richiesta: String,
    pub file: Vec<String>,
    #[serde(flatten)]
    pub extra: Extra,
}

impl Lavoro {
    fn quando(&self) -> Option<DateTime<FixedOffset>> {
        DateTime::parse_from_rfc3339(&self.fine).ok()
    }
}

impl std::fmt::Debug for Lavoro {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Lavoro")
            .field("esito", &self.esito)
            .field("durata_s", &self.durata_s)
            .field("caratteri_richiesta", &self.richiesta.chars().count())
            .field("file", &self.file.len())
            .field("extra", &self.extra.len())
            .finish()
    }
}

/// Il file intero. Ogni campo si legge da solo: un tipo sbagliato vale il valore di serie del
/// campo, un lavoro illeggibile si scarta da solo (`lista_tollerante`).
#[derive(Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Storico {
    /// [`aggiungi`] lo porta a [`FORMATO`]: il `Default` dà 0 (P18).
    #[serde(deserialize_with = "o_predefinito")]
    pub formato: u32,
    #[serde(deserialize_with = "o_predefinito")]
    pub totale: u64,
    /// I giorni con almeno un lavoro, `AAAA-MM-GG`, il più recente primo.
    #[serde(deserialize_with = "lista_tollerante")]
    pub giorni: Vec<String>,
    /// Il più nuovo primo.
    #[serde(deserialize_with = "lista_tollerante")]
    pub lavori: Vec<Lavoro>,
    #[serde(flatten)]
    pub extra: Extra,
}

impl std::fmt::Debug for Storico {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Storico")
            .field("formato", &self.formato)
            .field("totale", &self.totale)
            .field("giorni", &self.giorni.len())
            .field("lavori", &self.lavori.len())
            .field("extra", &self.extra.len())
            .finish()
    }
}

/// Com'è andata la lettura del file.
#[derive(Debug, PartialEq)]
pub enum Letto {
    /// File vuoto.
    Vuoto,
    Pieno(Storico),
    /// Troppo grande, non JSON o non un oggetto: si mette da parte e si riparte (Task 8).
    Rotto,
    /// `formato` più alto di [`FORMATO`]: non si legge, non si scrive, non si rinomina (D22).
    Futuro,
}

/// Il file letto, mai un panico (H1-11): oltre [`MASSIMO_BYTE`] o illeggibile → `Rotto`.
pub fn leggi(byte: &[u8]) -> Letto {
    if byte.len() > MASSIMO_BYTE {
        return Letto::Rotto;
    }
    if byte.iter().all(u8::is_ascii_whitespace) {
        return Letto::Vuoto;
    }
    let Ok(valore) = serde_json::from_slice::<serde_json::Value>(byte) else {
        return Letto::Rotto;
    };
    let Some(oggetto) = valore.as_object() else {
        return Letto::Rotto;
    };
    if oggetto.get("formato").and_then(serde_json::Value::as_u64).is_some_and(|f| f > u64::from(FORMATO)) {
        return Letto::Futuro;
    }
    match serde_json::from_value(valore) {
        Ok(s) => Letto::Pieno(s),
        Err(_) => Letto::Rotto,
    }
}

/// Un lavoro finito in testa allo storico: al più [`MASSIMO_LAVORI`]; il giorno di `fine` fra i
/// `giorni` (al più [`MASSIMO_GIORNI`], i più recenti, senza doppioni); `totale` + 1; `formato`
/// portato a [`FORMATO`].
pub fn aggiungi(s: &mut Storico, l: Lavoro) {
    s.formato = FORMATO;
    s.totale = s.totale.saturating_add(1);
    let giorno = l.quando().map(|q| q.date_naive());
    s.lavori.insert(0, l);
    s.lavori.truncate(MASSIMO_LAVORI);
    let mut giorni: BTreeSet<NaiveDate> =
        s.giorni.iter().filter_map(|g| NaiveDate::parse_from_str(g, FORMATO_GIORNO).ok()).collect();
    giorni.extend(giorno);
    s.giorni = giorni.iter().rev().take(MASSIMO_GIORNI).map(|g| g.format(FORMATO_GIORNO).to_string()).collect();
}

// ---------------------------------------------------------------------------------------------
// I lavori in corso (solo in memoria).
// ---------------------------------------------------------------------------------------------

struct InCorso {
    inizio: Instant,
    richiesta: String,
    file: BTreeSet<String>,
}

/// I lavori in corso, uno per sessione, al più [`MASSIMO_IN_CORSO`].
#[derive(Default)]
pub struct Lavori {
    in_corso: HashMap<String, InCorso>,
}

impl std::fmt::Debug for Lavori {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Lavori").field("in_corso", &self.in_corso.len()).finish()
    }
}

/// L'oscuramento di un campo di testo libero con un tetto di lunghezza (SG1, SG4): il titolo della
/// barra tagliato finisce con «…» (59 caratteri e «…»), che nasconderebbe il taglio a `oscura`
/// (un frammento di chiave non arriverebbe alla fine). Il «…» finale si toglie, il corpo si oscura
/// come tagliato (`troncato` vero col «…» o col corpo arrivato al tetto) e il «…» si rimette.
fn oscura_al_tetto(testo: &str, tetto: usize) -> String {
    match testo.strip_suffix('\u{2026}') {
        Some(corpo) => format!("{}\u{2026}", oscura(corpo, true)),
        None => oscura(testo, testo.chars().count() >= tetto - 1),
    }
}

impl Lavori {
    /// Un lavoro comincia (`UserPromptSubmit` o risposta dall'isola); uno già in corso della
    /// stessa sessione ricomincia. La richiesta: `troncato` si calcola sui caratteri ricevuti,
    /// **prima** della pulizia (P16: la pulizia accorcia, e un testo tagliato sembrerebbe intero),
    /// poi pulizia, oscuramento e infine il taglio a [`TAGLIO_RICHIESTA`]. Col diciassettesimo
    /// lavoro esce quello cominciato da più tempo.
    pub fn inizia(&mut self, sessione: &str, richiesta: &str, ora: Instant) {
        let troncato = richiesta.chars().count() >= MASSIMO_RICHIESTA;
        let oscurata = oscura(&testo_pulito(richiesta), troncato);
        let richiesta: String = oscurata.chars().take(TAGLIO_RICHIESTA).collect();
        if !self.in_corso.contains_key(sessione) && self.in_corso.len() >= MASSIMO_IN_CORSO {
            let vecchio = self.in_corso.iter().min_by_key(|(_, l)| l.inizio).map(|(s, _)| s.clone());
            if let Some(v) = vecchio {
                self.in_corso.remove(&v);
            }
        }
        self.in_corso.insert(sessione.to_owned(), InCorso { inizio: ora, richiesta, file: BTreeSet::new() });
    }

    /// Un file toccato dal lavoro in corso della sessione: al più [`MASSIMO_FILE_PER_LAVORO`],
    /// senza doppioni. Senza lavoro in corso non succede nulla.
    /// Il nome è testo libero che va su disco: passa da [`oscura`] (SG1), tagliato se arriva al
    /// tetto di `MASSIMO_FILE` dell'aiutante.
    pub fn file(&mut self, sessione: &str, nome: &str) {
        let Some(l) = self.in_corso.get_mut(sessione) else { return };
        let nome = oscura_al_tetto(&testo_pulito(nome), MASSIMO_FILE);
        if !nome.is_empty() && l.file.len() < MASSIMO_FILE_PER_LAVORO {
            l.file.insert(nome);
        }
    }

    /// Il lavoro della sessione finisce: durata = `ora` − inizio. Senza un `inizia` visto
    /// (isola avviata a metà) nessun lavoro: la durata non si sa (D25). Il progetto (titolo della
    /// sessione o cartella, testo libero) passa da [`oscura`] prima di andare su disco (SG1).
    pub fn finisci(
        &mut self,
        sessione: &str,
        esito: Esito,
        progetto: &str,
        ora: Instant,
        fine: DateTime<FixedOffset>,
    ) -> Option<Lavoro> {
        let l = self.in_corso.remove(sessione)?;
        Some(Lavoro {
            fine: fine.to_rfc3339_opts(chrono::SecondsFormat::Secs, false),
            durata_s: ora.saturating_duration_since(l.inizio).as_secs(),
            progetto: oscura_al_tetto(&testo_pulito(progetto), TETTO_PROGETTO),
            esito,
            richiesta: l.richiesta,
            file: l.file.into_iter().collect(),
            extra: Extra::new(),
        })
    }

    /// Il lavoro della sessione si butta (`SessionEnd`).
    pub fn togli(&mut self, sessione: &str) {
        self.in_corso.remove(sessione);
    }

    /// Tutti i lavori in corso si buttano (storico spento, D25).
    pub fn svuota(&mut self) {
        self.in_corso.clear();
    }

    /// Quanti lavori sono in corso (lo guardano solo i test).
    #[cfg(test)]
    pub fn in_corso(&self) -> usize {
        self.in_corso.len()
    }
}

// ---------------------------------------------------------------------------------------------
// I numeri e le righe della vista Storico.
// ---------------------------------------------------------------------------------------------

/// I tre numeri della sintesi.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Numeri {
    pub totale: u64,
    pub oggi: usize,
    pub di_fila: usize,
}

/// Lavori finiti = `totale`; oggi = lavori con `fine` di oggi; giorni di fila = giorni consecutivi
/// in `giorni` fino a oggi, o fino a ieri se oggi non ce n'è ancora uno.
pub fn numeri(s: &Storico, oggi: NaiveDate) -> Numeri {
    let giorni: BTreeSet<NaiveDate> =
        s.giorni.iter().filter_map(|g| NaiveDate::parse_from_str(g, FORMATO_GIORNO).ok()).collect();
    let mut giorno = if giorni.contains(&oggi) { Some(oggi) } else { oggi.pred_opt() };
    let mut di_fila = 0;
    while let Some(g) = giorno.filter(|g| giorni.contains(g)) {
        di_fila += 1;
        giorno = g.pred_opt();
    }
    let oggi_n = s.lavori.iter().filter(|l| l.quando().is_some_and(|q| q.date_naive() == oggi)).count();
    Numeri { totale: s.totale, oggi: oggi_n, di_fila }
}

/// «128 lavori finiti · 7 oggi · 5 giorni di fila», coi singolari.
pub fn sintesi(n: &Numeri) -> String {
    let lavori = if n.totale == 1 { "lavoro finito" } else { "lavori finiti" };
    let giorni = if n.di_fila == 1 { "giorno" } else { "giorni" };
    format!("{} {lavori} · {} oggi · {} {giorni} di fila", n.totale, n.oggi, n.di_fila)
}

/// «4:12», «1:02:03».
fn durata_breve(s: u64) -> String {
    let (h, m, s) = (s / 3600, s / 60 % 60, s % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

/// «4 min 12 s», «48 s», «4 min», «1 h 2 min».
fn durata_lunga(s: u64) -> String {
    let (h, m, s) = (s / 3600, s / 60 % 60, s % 60);
    match (h, m, s) {
        (0, 0, s) => format!("{s} s"),
        (0, m, 0) => format!("{m} min"),
        (0, m, s) => format!("{m} min {s} s"),
        (h, 0, _) => format!("{h} h"),
        (h, m, _) => format!("{h} h {m} min"),
    }
}

/// Come si chiama un giorno nelle intestazioni: «OGGI», «IERI», «VEN 18 DIC».
fn nome_giorno(g: NaiveDate, oggi: NaiveDate) -> String {
    if g == oggi {
        "OGGI".into()
    } else if Some(g) == oggi.pred_opt() {
        "IERI".into()
    } else {
        crate::orologio::data_breve(g.and_time(chrono::NaiveTime::MIN))
    }
}

/// «lista.rs · lista_test.rs · +2»: i primi due nomi e quanti altri.
fn elenco_file(file: &[String]) -> String {
    let mut parti: Vec<String> = file.iter().take(2).map(|f| testo_pulito(f)).collect();
    if file.len() > 2 {
        parti.push(format!("+{}", file.len() - 2));
    }
    parti.join(" · ")
}

fn campo(etichetta: &str, valore: &str) -> CampoDettaglioUi {
    CampoDettaglioUi { etichetta: etichetta.into(), valore: valore.into(), caldo: false }
}

/// La riga di un lavoro (`indice` nello storico, che fa da id per «Copia richiesta»). Nell'elenco:
/// il segno dell'esito in `chi`, il progetto in `nome`, l'ora di fine in `cosa`, la durata breve in
/// `valore`; la capsula è `parola`. Nel dettaglio: «my-shop · fatto · 4 min 12 s», «oggi alle
/// 15:08», la richiesta tra « » in `sotto`, «FILE» coi nomi, l'azione «Copia richiesta».
fn riga_lavoro(indice: usize, l: &Lavoro, quando: DateTime<FixedOffset>, oggi: NaiveDate) -> RigaModuloUi {
    let progetto = testo_pulito(&l.progetto);
    let richiesta = testo_pulito(&l.richiesta);
    let ora = format!("{:02}:{:02}", quando.hour(), quando.minute());
    let giorno = match nome_giorno(quando.date_naive(), oggi).as_str() {
        "OGGI" => "oggi".to_owned(),
        "IERI" => "ieri".to_owned(),
        altro => altro.to_lowercase(),
    };
    let lunga = durata_lunga(l.durata_s);
    let finito = format!("finito {giorno} alle {ora}");
    let narratore = [progetto.as_str(), l.esito.parola(), finito.as_str(), lunga.as_str()]
        .into_iter()
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join(", ");
    let (azione_id, azione_testo) = if richiesta.is_empty() { ("", "") } else { (COPIA, "Copia richiesta") };
    RigaModuloUi {
        id: indice.to_string().into(),
        tono: l.esito.tono(),
        parola: l.esito.capsula().into(),
        nome: progetto.as_str().into(),
        chi: l.esito.segno().into(),
        cosa: ora.as_str().into(),
        valore: durata_breve(l.durata_s).into(),
        narratore: narratore.into(),
        sotto: if richiesta.is_empty() { String::new() } else { format!("«{richiesta}»") }.into(),
        d1: campo("Lavoro", &format!("{progetto} · {} · {lunga}", l.esito.parola())),
        d2: campo("Fine", &format!("{giorno} alle {ora}")),
        d3: if l.file.is_empty() { CampoDettaglioUi::default() } else { campo("FILE", &elenco_file(&l.file)) },
        azione_id: azione_id.into(),
        azione_testo: azione_testo.into(),
        voce: "".into(),
        attesa: -1,
    }
}

/// L'intestazione di un giorno: `parola` «giorno» e `id` vuoto, non si sceglie (D23).
fn riga_giorno(g: NaiveDate, oggi: NaiveDate) -> RigaModuloUi {
    let nome = nome_giorno(g, oggi);
    let narratore = match nome.as_str() {
        "OGGI" => "oggi".to_owned(),
        "IERI" => "ieri".to_owned(),
        altro => crate::orologio::data_per_esteso(altro).unwrap_or_else(|| altro.to_lowercase()),
    };
    RigaModuloUi {
        tono: TonoModuloUi::Vuoto,
        parola: "giorno".into(),
        nome: nome.into(),
        narratore: narratore.into(),
        attesa: -1,
        ..Default::default()
    }
}

/// Le righe della vista Storico per giorno (il più recente primo), ognuno con la sua
/// intestazione. `cerca` (maiuscole indifferenti) tiene i soli lavori con quel testo nella
/// richiesta o nel progetto; le intestazioni rimaste senza lavori spariscono. Il filtro gira in
/// memoria e non va mai nei log (D23).
pub fn righe(s: &Storico, cerca: &str, oggi: NaiveDate) -> Vec<RigaModuloUi> {
    let cerca = testo_pulito(cerca).to_lowercase();
    let mut fuori = Vec::new();
    let mut ultimo: Option<NaiveDate> = None;
    for (i, l) in s.lavori.iter().enumerate() {
        let Some(quando) = l.quando() else { continue };
        let trovato = cerca.is_empty()
            || l.richiesta.to_lowercase().contains(&cerca)
            || l.progetto.to_lowercase().contains(&cerca);
        if !trovato {
            continue;
        }
        let giorno = quando.date_naive();
        if ultimo != Some(giorno) {
            fuori.push(riga_giorno(giorno, oggi));
            ultimo = Some(giorno);
        }
        fuori.push(riga_lavoro(i, l, quando, oggi));
    }
    fuori
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::TonoModuloUi;

    /// SG4: un titolo di 60 caratteri tagliato dalla barra (59 e «…») che finisce con un frammento
    /// di chiave più corto della soglia: il frammento si nasconde anche nel progetto e nei file.
    #[test]
    fn titolo_tagliato_con_frammento_di_chiave() {
        let t0 = std::time::Instant::now();
        let fine = chrono::Local::now().fixed_offset();
        for frammento in ["ghp_Ab12Ab12", "AIzaSyAb12", "sk-ant-api03-ab", "eyJhbGciOi.eyJzd"] {
            let corpo = format!("{} {frammento}", "x".repeat(59 - frammento.chars().count() - 1));
            let titolo = format!("{corpo}\u{2026}");
            assert_eq!(titolo.chars().count(), TETTO_PROGETTO, "{titolo}");
            let atteso = format!("{} {NASCOSTO}\u{2026}", "x".repeat(59 - frammento.chars().count() - 1));
            let mut l = Lavori::default();
            l.inizia("s", "r", t0);
            l.file("s", &titolo);
            let lavoro = l.finisci("s", Esito::Fatto, &titolo, t0, fine).unwrap();
            assert_eq!(lavoro.progetto, atteso, "progetto con {frammento}");
            assert_eq!(lavoro.file, std::slice::from_ref(&atteso), "file con {frammento}");
            assert!(!lavoro.progetto.contains(frammento));
        }
        // Un titolo intero (non tagliato) con lo stesso frammento corto resta com'è.
        let mut l = Lavori::default();
        l.inizia("s", "r", t0);
        let intero = l.finisci("s", Esito::Fatto, "prova ghp_Ab12Ab12", t0, fine).unwrap();
        assert_eq!(intero.progetto, "prova ghp_Ab12Ab12");
    }
    use chrono::{DateTime, FixedOffset, NaiveDate, TimeZone};
    use serde_json::json;
    use std::time::Duration;

    fn giorno(a: i32, m: u32, g: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(a, m, g).unwrap()
    }

    fn istante(d: NaiveDate, h: u32, m: u32, s: u32) -> DateTime<FixedOffset> {
        FixedOffset::east_opt(3600).unwrap().from_local_datetime(&d.and_hms_opt(h, m, s).unwrap()).unwrap()
    }

    fn lavoro(fine: DateTime<FixedOffset>, durata_s: u64, progetto: &str, esito: Esito, richiesta: &str, file: &[&str]) -> Lavoro {
        Lavoro {
            fine: fine.to_rfc3339_opts(chrono::SecondsFormat::Secs, false),
            durata_s,
            progetto: progetto.into(),
            esito,
            richiesta: richiesta.into(),
            file: file.iter().map(|f| f.to_string()).collect(),
            extra: Extra::new(),
        }
    }

    fn json_lavoro(durata: serde_json::Value, esito: &str) -> serde_json::Value {
        json!({ "fine": "2026-12-16T15:12:40+01:00", "durata_s": durata, "progetto": "my-shop",
                "esito": esito, "richiesta": "r", "file": ["lista.rs"] })
    }

    #[test]
    fn oscura_le_forme_note() {
        let jwt = "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.SflKxwRJSMeKKF2QT4fwpMeJf36POk6yJV_adQssw5c";
        let forme: Vec<(String, &str)> = vec![
            (format!("sk-ant-api03-{}", "a1B2".repeat(8)), "[nascosto]"),
            (format!("sk-{}", "A1b2_".repeat(7)), "[nascosto]"),
            (format!("ghp_{}", "Ab12".repeat(9)), "[nascosto]"),
            (format!("gho_{}", "Ab12".repeat(9)), "[nascosto]"),
            (format!("ghu_{}", "Ab12".repeat(9)), "[nascosto]"),
            (format!("ghs_{}", "Ab12".repeat(9)), "[nascosto]"),
            (format!("ghr_{}", "Ab12".repeat(9)), "[nascosto]"),
            (format!("github_pat_{}", "11ABC_def".repeat(3)), "[nascosto]"),
            ("AKIAIOSFODNN7EXAMPLE".into(), "[nascosto]"),
            ("xoxa-1234567890-abc".into(), "[nascosto]"),
            ("xoxb-1234567890-abc".into(), "[nascosto]"),
            ("xoxp-1234567890-abc".into(), "[nascosto]"),
            (format!("AIza{}", "Sy_-0123456789abcdefghijklmnopqrstu"), "[nascosto]"),
            (jwt.into(), "[nascosto]"),
            ("-----BEGIN RSA PRIVATE KEY----- MIIEowIBAAKCAQEAzz -----END RSA PRIVATE KEY-----".into(), "[nascosto]"),
            ("-----BEGIN PGP PRIVATE KEY BLOCK----- lQOYBF -----END PGP PRIVATE KEY BLOCK-----".into(), "[nascosto]"),
            ("password=hunter2".into(), "password=[nascosto]"),
            ("passwd: hunter2".into(), "passwd: [nascosto]"),
            ("TOKEN=abc123".into(), "TOKEN=[nascosto]"),
            ("Secret=\"due parole\"".into(), "Secret=\"[nascosto]\""),
            ("OPENAI_API_KEY=xyz-123".into(), "OPENAI_API_KEY=[nascosto]"),
            ("apikey:xyz".into(), "apikey:[nascosto]"),
            ("db_password = q1w2e3".into(), "db_password = [nascosto]"),
            ("https://x.it/a?token=abc123&b=c".into(), "https://x.it/a?token=[nascosto]"),
            ("{\"password\": \"hunter2\"}".into(), "{\"password\": \"[nascosto]\"}"),
            ("'api_key':'xyz'".into(), "'api_key':'[nascosto]'"),
            ("\"access_token\":\"abc\"".into(), "\"access_token\":\"[nascosto]\""),
        ];
        for (segreto, atteso) in &forme {
            let fuori = oscura(&format!("prima {segreto} dopo"), false);
            assert_eq!(fuori, format!("prima {atteso} dopo"), "forma: {segreto}");
            assert!(fuori.contains(NASCOSTO));
        }
        // Un blocco di chiave senza la fine: nascosto fino alla fine del testo.
        assert_eq!(oscura("chiave -----BEGIN PRIVATE KEY----- MIIEvQIBADAN", false), "chiave [nascosto]");
        // Due forme nello stesso testo.
        assert_eq!(
            oscura("a AKIAIOSFODNN7EXAMPLE b password=x c", false),
            "a [nascosto] b password=[nascosto] c"
        );
    }

    #[test]
    fn parole_chiave_in_fondo_agli_identificatori() {
        for (segreto, atteso) in [
            ("authToken=abc123", "authToken=[nascosto]"),
            ("clientSecret: x", "clientSecret: [nascosto]"),
            ("x-api-key: x", "x-api-key: [nascosto]"),
            ("X-Auth-Token: x", "X-Auth-Token: [nascosto]"),
            ("myPassword=x", "myPassword=[nascosto]"),
            ("\"refreshToken\":\"abc\"", "\"refreshToken\":\"[nascosto]\""),
        ] {
            assert_eq!(oscura(&format!("prima {segreto} dopo"), false), format!("prima {atteso} dopo"), "{segreto}");
        }
        // Senza `=` o `:` dopo, o con `::`, nulla cambia.
        for testo in ["usa authToken qui", "myPassword è lunga", "un tokenizer=bert", "AuthToken::new()"] {
            assert_eq!(oscura(testo, false), testo);
        }
    }

    #[test]
    fn operatori_schemi_e_virgolette() {
        for (segreto, atteso) in [
            ("token => abc123def", "token => [nascosto]"),
            ("password := hunter22", "password := [nascosto]"),
            ("token==abc", "token==[nascosto]"),
            ("Authorization: Bearer eyJhbGciOi.abc", "Authorization: Bearer [nascosto]"),
            ("token: Bearer abcdef123456", "token: Bearer [nascosto]"),
            ("authorization: Basic dXNlcjpwYXNz", "authorization: Basic [nascosto]"),
            ("Authorization: token ghx123", "Authorization: token [nascosto]"),
            (r#"password="ab\"cd""#, r#"password="[nascosto]""#),
            ("{\"password\":\"x\"}", "{\"password\":\"[nascosto]\"}"),
            ("'token=abc'", "'token=[nascosto]'"),
            ("password=ab\"cd", "password=[nascosto]"),
        ] {
            assert_eq!(oscura(&format!("prima {segreto} dopo"), false), format!("prima {atteso} dopo"), "{segreto}");
        }
        // `Authorization` senza schema resta com'è.
        assert_eq!(oscura("Authorization: niente", false), "Authorization: niente");
        // Una virgoletta con la barra rovesciata in fondo al testo non fa uscire dai limiti.
        assert_eq!(oscura(r#"password="ab\"#, false), r#"password="[nascosto]"#);
    }

    #[test]
    fn giro_1_virgolette_seguiti_pem_escape() {
        let pem = "-----BEGIN RSA PRIVATE KEY----- MIIEowIBAAK CQEAzz -----END RSA PRIVATE KEY-----";
        let (secret_pem, token_pem) = (format!("secret: {pem}"), format!("token={pem}"));
        let mut sbagliati: Vec<String> = Vec::new();
        for (segreto, atteso) in [
            // I1: `Authorization` col valore fra virgolette.
            ("{\"Authorization\": \"Bearer abcdef123456\"}", "{\"Authorization\": \"Bearer [nascosto]\"}"),
            ("headers = {'Authorization': 'Basic dXNlcjpwYXNz'}", "headers = {'Authorization': 'Basic [nascosto]'}"),
            ("Authorization: \"Bearer x\"", "Authorization: \"Bearer [nascosto]\""),
            // I2: seguiti camelCase, con cifra, e il plurale.
            ("secretKey=hunter2xyz", "secretKey=[nascosto]"),
            (
                "secretAccessKey: 'wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY'",
                "secretAccessKey: '[nascosto]'",
            ),
            ("\"SecretAccessKey\": \"x\"", "\"SecretAccessKey\": \"[nascosto]\""),
            ("passwordHash=abc", "passwordHash=[nascosto]"),
            ("password2=abc", "password2=[nascosto]"),
            ("api_keys=abc", "api_keys=[nascosto]"),
            ("passwordLength: 12", "passwordLength: [nascosto]"),
            ("myTokenCount=3", "myTokenCount=[nascosto]"),
            // I4: barre rovesciate e `===`.
            ("curl -d \"{\\\"password\\\":\\\"hunter 2\\\"}\"", "curl -d \"{\\\"password\\\":\\\"[nascosto]\\\"}\""),
            ("password=\\\"ab cd\\\"", "password=\\\"[nascosto]\\\""),
            ("password === \"hunter2\"", "password === \"[nascosto]\""),
            ("if (password === \"admin123\")", "if (password === \"[nascosto]\")"),
            ("password=ab\\ cd", "password=[nascosto]"),
            // I3: una parola chiave prima di un blocco PEM lo nasconde intero.
            (secret_pem.as_str(), "secret: [nascosto]"),
            (token_pem.as_str(), "token=[nascosto]"),
            // Le minuscole dopo la parola non sono un seguito: restano in chiaro.
            ("secretary: Anna", "secretary: Anna"),
            ("un tokenizer=bert", "un tokenizer=bert"),
            ("Authorization: \"niente\"", "Authorization: \"niente\""),
        ] {
            let (fuori, attesa) = (oscura(&format!("prima {segreto} dopo"), false), format!("prima {atteso} dopo"));
            if fuori != attesa {
                sbagliati.push(format!("{segreto} → {fuori}"));
            }
        }
        if oscura("client_secret: -----BEGIN PRIVATE KEY----- MIIEv", false) != "client_secret: [nascosto]" {
            sbagliati.push("PEM senza fine dopo client_secret".into());
        }
        assert!(sbagliati.is_empty(), "{} casi sbagliati:\n{}", sbagliati.len(), sbagliati.join("\n"));
    }

    #[test]
    fn indurimento_escape_forme_maiuscole_markdown() {
        let pem = "-----BEGIN RSA PRIVATE KEY----- MIIEowIBAAK CQEAzz -----END RSA PRIVATE KEY-----";
        let (b_pem, lista_pem, key_pem) =
            (format!("secret: b\"{pem}\""), format!("secret: [\"{pem}\"]"), format!("secret: key={pem}"));
        let mut sbagliati: Vec<String> = Vec::new();
        for (segreto, atteso) in [
            // 1: escape a più livelli dentro un valore fra `\"`.
            (r#"{\"password\": \"a\\\"b\"}"#, r#"{\"password\": \"[nascosto]\"}"#),
            (r#"{\"password\": \"a\\\\\"}"#, r#"{\"password\": \"[nascosto]\"}"#),
            // 2: forme strutturate in mezzo al valore.
            (b_pem.as_str(), "secret: [nascosto]\""),
            (lista_pem.as_str(), "secret: [nascosto]\"]"),
            (key_pem.as_str(), "secret: [nascosto]"),
            // 3: virgolette dopo lo schema.
            ("token: Bearer \"abc def\"", "token: Bearer \"[nascosto]\""),
            ("Authorization: Basic 'xyz'", "Authorization: Basic '[nascosto]'"),
            (r#"Authorization: Bearer \"abc def\""#, r#"Authorization: Bearer \"[nascosto]\""#),
            // 4: parola chiave in maiuscolo con un seguito maiuscolo attaccato.
            ("SECRETKEY=hunter2", "SECRETKEY=[nascosto]"),
            ("AWSSECRETACCESSKEY=x", "AWSSECRETACCESSKEY=[nascosto]"),
            ("PASSWORDHASH=x", "PASSWORDHASH=[nascosto]"),
            ("APIKEYID=x", "APIKEYID=[nascosto]"),
            ("TOKENIZER=bert", "TOKENIZER=[nascosto]"),
            ("TOKEN2=x", "TOKEN2=[nascosto]"),
            ("secretkey=hunter2", "secretkey=hunter2"),
            // 5: `!=` e `!==`.
            ("password != 'hunter2'", "password != '[nascosto]'"),
            ("password !== \"x\"", "password !== \"[nascosto]\""),
            ("password! ok", "password! ok"),
            // 6: enfasi Markdown fra parola, operatore e valore.
            ("**Password:** hunter2", "**Password:** [nascosto]"),
            ("**Password**: hunter2", "**Password**: [nascosto]"),
            ("__token__ = abc", "__token__ = [nascosto]"),
            ("*password* = _abc_", "*password* = _[nascosto]"),
        ] {
            let (fuori, attesa) = (oscura(&format!("prima {segreto} dopo"), false), format!("prima {atteso} dopo"));
            if fuori != attesa {
                sbagliati.push(format!("{segreto} → {fuori}"));
            }
        }
        assert!(sbagliati.is_empty(), "{} casi sbagliati:\n{}", sbagliati.len(), sbagliati.join("\n"));
        // Bordi: barre rovesciate in fondo, virgolette non chiuse, emoji, schema senza valore.
        for (testo, atteso) in [
            (r#"password=\"a\\"#, r#"password=\"[nascosto]"#),
            (r#"password=\"a\"#, r#"password=\"[nascosto]"#),
            (r#"password=\""#, r#"password=\""#),
            ("password=\\", "password=[nascosto]"),
            ("password=\"abc", "password=\"[nascosto]"),
            ("token: Bearer", "token: [nascosto]"),
            ("token: Bearer \"", "token: Bearer \""),
            ("token=😀😀 ok è", "token=[nascosto] ok è"),
            ("**Password:**", "**Password:**"),
            ("password !=", "password !="),
        ] {
            assert_eq!(oscura(testo, false), atteso, "{testo}");
            let _ = oscura(testo, true);
        }
    }

    #[test]
    fn punto_esclamativo_nel_valore() {
        for (testo, atteso) in [
            ("password:!hunter2", "password:[nascosto]"),
            ("password=!hunter2", "password=[nascosto]"),
            ("password != 'x'", "password != '[nascosto]'"),
            ("password !== \"x\"", "password !== \"[nascosto]\""),
            ("password!", "password!"),
        ] {
            assert_eq!(oscura(&format!("prima {testo} dopo"), false), format!("prima {atteso} dopo"), "{testo}");
        }
    }

    #[test]
    fn oscura_segreto_tagliato() {
        assert_eq!(oscura("usa questa sk-ant-api03-ab", true), "usa questa [nascosto]");
        assert_eq!(oscura("usa questa sk-ant-api03-ab", false), "usa questa sk-ant-api03-ab");
        assert_eq!(oscura("usa sk-ant-api03-ab e poi", true), "usa sk-ant-api03-ab e poi");
        assert_eq!(oscura("installa sk-learn", true), "installa sk-learn");
        // Gli altri prefissi specifici, tagliati alla fine.
        for (testo, atteso) in [
            ("vedi ghp_abc", "vedi [nascosto]"),
            ("vedi github_pat_11A", "vedi [nascosto]"),
            ("vedi AKIAIOSF", "vedi [nascosto]"),
            ("vedi xoxb-12", "vedi [nascosto]"),
            ("vedi AIzaSy", "vedi [nascosto]"),
            ("vedi eyJhbGciOi.eyJzd", "vedi [nascosto]"),
            ("vedi -----BEGIN RSA PRIV", "vedi [nascosto]"),
        ] {
            assert_eq!(oscura(testo, true), atteso, "{testo}");
            assert_eq!(oscura(testo, false), testo, "{testo}");
        }
    }

    /// Raccoglie i casi in cui `oscura(prima {testo} dopo)` non dà `prima {atteso} dopo`.
    fn casi_sbagliati(casi: &[(&str, &str)], troncato: bool) -> Vec<String> {
        casi.iter()
            .filter_map(|(testo, atteso)| {
                let fuori = oscura(&format!("prima {testo} dopo"), troncato);
                (fuori != format!("prima {atteso} dopo")).then(|| format!("{testo} → {fuori}"))
            })
            .collect()
    }

    /// H1-bis (AP2, forma 1): l'URL con le credenziali perde la sola password, per ogni schema;
    /// l'utente e l'host restano.
    #[test]
    fn url_con_credenziali() {
        let sbagliati = casi_sbagliati(
            &[
                ("https://paolo:hunter2@ha.lan:8123/x", "https://paolo:[nascosto]@ha.lan:8123/x"),
                ("postgres://app:s3gr3t0@db.lan:5432/negozio", "postgres://app:[nascosto]@db.lan:5432/negozio"),
                ("redis://:pw-finta@cache.lan", "redis://:[nascosto]@cache.lan"),
                ("mongodb+srv://u:p@cluster0.x.net/?w=1", "mongodb+srv://u:[nascosto]@cluster0.x.net/?w=1"),
                ("ftp://anna:p@ss@ftp.lan", "ftp://anna:[nascosto]@ftp.lan"),
                ("\"amqp://u:p:q@h#f\"", "\"amqp://u:[nascosto]@h#f\""),
                ("(https://u:pw@h?x=1)", "(https://u:[nascosto]@h?x=1)"),
                ("DATABASE_URL=postgres://u:pw@h/db", "DATABASE_URL=postgres://u:[nascosto]@h/db"),
            ],
            false,
        );
        assert!(sbagliati.is_empty(), "{} casi sbagliati:\n{}", sbagliati.len(), sbagliati.join("\n"));
    }

    /// H1-bis (AP2, forma 1, casi negativi e testo tagliato).
    #[test]
    fn url_senza_password_e_url_tagliato() {
        for testo in [
            "https://paolo@ha.lan/x",
            "ssh://git@github.com/paolo/isola.git",
            "http://ha.lan:8123/x?y=a@b",
            "http://ha.lan:8123/x",
            "scrivi a paolo@example.com",
            "https://a:b",
            "https://u:@h",
            "nota: vedi https://x.it",
        ] {
            assert_eq!(oscura(testo, false), testo, "{testo}");
        }
        // Tagliato dentro la userinfo, dopo `:` e senza `@`: il pezzo finale si nasconde.
        assert_eq!(oscura("usa postgres://app:s3gr", true), "usa postgres://app:[nascosto]");
        assert_eq!(oscura("usa postgres://app:s3gr", false), "usa postgres://app:s3gr");
        // Anche una porta alla fine di un testo tagliato (non si distingue da una password tagliata).
        assert_eq!(oscura("apri http://ha.lan:81", true), "apri http://ha.lan:[nascosto]");
        // Senza `:` o col `:` vuoto alla fine nulla cambia.
        assert_eq!(oscura("usa postgres://app", true), "usa postgres://app");
        assert_eq!(oscura("usa postgres://app:", true), "usa postgres://app:");
    }

    /// H1-bis (AP2, forma 2): il valore dopo le opzioni segrete della riga di comando, separato da
    /// spazi o da `=`; virgolette rispettate.
    #[test]
    fn opzioni_della_riga_di_comando() {
        let mut casi: Vec<(String, String)> = Vec::new();
        for opzione in [
            "--password", "--passwd", "--pass", "--token", "--secret", "--api-key", "--apikey", "--access-token",
            "--auth-token", "--client-secret",
        ] {
            casi.push((format!("{opzione} s3gr3t0"), format!("{opzione} [nascosto]")));
            casi.push((format!("{opzione}=s3gr3t0"), format!("{opzione}=[nascosto]")));
            let maiuscola = opzione.to_uppercase();
            casi.push((format!("{maiuscola}   s3gr3t0"), format!("{maiuscola}   [nascosto]")));
        }
        for (testo, atteso) in [
            ("mysql -u root --password \"due parole\" -h db", "mysql -u root --password \"[nascosto]\" -h db"),
            ("gh auth --token 'abc def'", "gh auth --token '[nascosto]'"),
            ("--token\tabc123", "--token\t[nascosto]"),
            ("--pass=\"a b\"", "--pass=\"[nascosto]\""),
        ] {
            casi.push((testo.into(), atteso.into()));
        }
        let casi: Vec<(&str, &str)> = casi.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
        let sbagliati = casi_sbagliati(&casi, false);
        assert!(sbagliati.is_empty(), "{} casi sbagliati:\n{}", sbagliati.len(), sbagliati.join("\n"));
    }

    /// H1-bis (AP2, forma 2, casi negativi): l'opzione in fondo al testo, `-p`, i nomi più lunghi,
    /// l'opzione seguita da un'altra opzione.
    #[test]
    fn opzioni_della_riga_di_comando_negative() {
        for testo in [
            "usa --token",
            "usa --token ",
            "mysql -p s3gr3t0",
            "--token-file ./t.txt",
            "--passphrase-file x",
            "--tokens 3",
            "--password --verbose",
            "bypass=true",
            "compass: nord",
        ] {
            assert_eq!(oscura(testo, false), testo, "{testo}");
            assert_eq!(oscura(testo, true), testo, "{testo}");
        }
        assert_eq!(oscura("usa --token abc", true), "usa --token [nascosto]");
    }

    /// H1-bis (AP2, forma 3): `Bearer`, `Basic`, `Token` anche senza `Authorization` davanti.
    #[test]
    fn schema_isolato() {
        let sbagliati = casi_sbagliati(
            &[
                ("curl -H Bearer eyJhbGciOiJIUzI1NiJ9abc", "curl -H Bearer [nascosto]"),
                ("Basic dXNlcjpwYXNz", "Basic [nascosto]"),
                ("bearer 3f786850e387550f", "bearer [nascosto]"),
                ("TOKEN ab12cd34", "TOKEN [nascosto]"),
                ("Token abc-def_ghi.123~+/=", "Token [nascosto]"),
                ("\"Bearer abcdef123456\"", "\"Bearer [nascosto]\""),
                ("Bearer   abcdef123456,", "Bearer   [nascosto],"),
            ],
            false,
        );
        assert!(sbagliati.is_empty(), "{} casi sbagliati:\n{}", sbagliati.len(), sbagliati.join("\n"));
    }

    /// H1-bis (AP2, forma 3, prosa): le parole normali dopo `Bearer`, `Basic`, `Token` restano.
    #[test]
    fn schema_isolato_in_prosa() {
        for testo in [
            "Token di accesso",
            "il token di accesso scade",
            "Bearer authentication",
            "Basic internationalization",
            "Token generation",
            "BASIC PROGRAMMING",
            "Basic TypeScript",
            "token src/storico.rs",
            "Bearer token-exchange",
            "Bearer abc1234",
            "il token è scaduto",
            "Token accessibilità",
            "Bearer",
        ] {
            assert_eq!(oscura(testo, false), testo, "{testo}");
            assert_eq!(oscura(&format!("{testo} e poi"), true), format!("{testo} e poi"), "{testo}");
        }
    }

    /// H1-bis (AP2, forma 3, testo tagliato): dopo `Bearer` il pezzo finale si nasconde sempre;
    /// dopo `Basic` e `Token` solo con un segno di gettone (una cifra, `=`, `+`, due gobbe).
    #[test]
    fn schema_isolato_tagliato() {
        for (testo, atteso) in [
            ("vedi Bearer abc", "vedi Bearer [nascosto]"),
            ("vedi Basic dX4", "vedi Basic [nascosto]"),
            ("vedi il token d", "vedi il token d"),
            ("vedi Basic au", "vedi Basic au"),
        ] {
            assert_eq!(oscura(testo, true), atteso, "{testo}");
        }
        assert_eq!(oscura("vedi Bearer abc", false), "vedi Bearer abc");
    }

    /// Revisione di sicurezza H1-bis, SG-a: con un operatore dopo l'opzione vince la parola chiave
    /// (schemi, forme strutturate); nella forma con lo spazio lo schema si salta e il valore si
    /// allunga sulle forme strutturate.
    #[test]
    fn sg_a_opzione_con_operatore_schema_e_forme_strutturate() {
        let pem = "-----BEGIN RSA PRIVATE KEY----- MIIEowIBAAK CQEAzz -----END RSA PRIVATE KEY-----";
        let (uguale_pem, spazio_pem) = (format!("--token=b\"{pem}\""), format!("--secret {pem}"));
        let sbagliati = casi_sbagliati(
            &[
                ("--token=Bearer abcdef123456", "--token=Bearer [nascosto]"),
                ("--token Bearer abcdef123456", "--token Bearer [nascosto]"),
                ("--auth-token Basic 'abc def'", "--auth-token Basic '[nascosto]'"),
                ("--password = hunter2", "--password = [nascosto]"),
                ("--pass = hunter2", "--pass = [nascosto]"),
                ("--access-token: abc", "--access-token: [nascosto]"),
                (uguale_pem.as_str(), "--token=[nascosto]\""),
                (spazio_pem.as_str(), "--secret [nascosto]"),
            ],
            false,
        );
        assert!(sbagliati.is_empty(), "{} casi sbagliati:\n{}", sbagliati.len(), sbagliati.join("\n"));
    }

    /// Revisione di sicurezza H1-bis, SG-b: lo schema isolato non ferma un valore che la parola
    /// chiave nasconderebbe, e `=` conta solo come riempimento base64 finale.
    #[test]
    fn sg_b_schema_non_ferma_la_parola_chiave() {
        let sbagliati = casi_sbagliati(
            &[
                ("basic password=\"hunter2x\"", "basic password=\"[nascosto]\""),
                ("basic password=P@ss!", "basic password=[nascosto]"),
                ("Bearer --token abc", "Bearer --token [nascosto]"),
                ("Basic abcdefgh==", "Basic [nascosto]"),
                ("Basic abcdefgh=\"x\"", "Basic abcdefgh=\"x\""),
                ("Token abc=defgh", "Token abc=defgh"),
            ],
            false,
        );
        assert!(sbagliati.is_empty(), "{} casi sbagliati:\n{}", sbagliati.len(), sbagliati.join("\n"));
    }

    /// Revisione di sicurezza H1-bis, SG-c: una password con `/`, `?` o `#` non ferma la ricerca
    /// della `@`; dopo una porta numerica sì (`/x?y=a@b` è il percorso).
    #[test]
    fn sg_c_password_con_barra_domanda_cancelletto() {
        let sbagliati = casi_sbagliati(
            &[
                ("https://u:pa/ss@h.lan/x", "https://u:[nascosto]@h.lan/x"),
                ("postgres://app:p?w#d@db/negozio", "postgres://app:[nascosto]@db/negozio"),
                ("\"redis://:a/b@cache\"", "\"redis://:[nascosto]@cache\""),
                ("http://ha.lan:8123/x?y=a@b", "http://ha.lan:8123/x?y=a@b"),
                ("\"http://ha.lan:8123/a@b\"", "\"http://ha.lan:8123/a@b\""),
                ("https://u:pa/ss\" scrivi a@b", "https://u:pa/ss\" scrivi a@b"),
                ("https://x.it/a:b@c", "https://x.it/a:b@c"),
            ],
            false,
        );
        assert!(sbagliati.is_empty(), "{} casi sbagliati:\n{}", sbagliati.len(), sbagliati.join("\n"));
        assert_eq!(oscura("usa https://u:pa/s", true), "usa https://u:[nascosto]");
    }

    /// Giro 1, R1: una forma nuova che parte a sinistra non taglia una forma più lunga che
    /// comincia dentro di lei (vince la fine più lontana): mai meno nascosto di 68d8444.
    #[test]
    fn giro_1_r1_vince_la_fine_piu_lontana() {
        let pem = "-----BEGIN RSA PRIVATE KEY----- MIIEowIBAAKCAQEAzzSEGRETOBODY qwertyuiop -----END RSA PRIVATE KEY-----";
        let (basic, bearer, token) = (format!("Basic +{pem}"), format!("Bearer _{pem}"), format!("token x=={pem}"));
        let sbagliati = casi_sbagliati(
            &[
                (basic.as_str(), "Basic [nascosto]"),
                (bearer.as_str(), "Bearer _[nascosto]"),
                (token.as_str(), "token x==[nascosto]"),
                ("--secret password = hunter2", "--secret [nascosto]"),
                ("--token api_key=\"a b c\"", "--token [nascosto]\""),
                ("--pass  token= abcghp_", "--pass  [nascosto]"),
            ],
            false,
        );
        assert!(sbagliati.is_empty(), "{} casi sbagliati:\n{}", sbagliati.len(), sbagliati.join("\n"));
    }

    /// Giro 1, SG-d: dentro il gettone di uno schema comincia una parola chiave che va più lontano:
    /// si nasconde fino alla sua fine, invece di lasciar perdere lo schema.
    #[test]
    fn giro_1_sg_d_schema_fino_alla_fine_piu_lontana() {
        let sbagliati = casi_sbagliati(
            &[
                ("Bearer my-secret-abc12345: testo", "Bearer [nascosto]"),
                ("Token x1-password=abc def", "Token [nascosto] def"),
            ],
            false,
        );
        assert!(sbagliati.is_empty(), "{} casi sbagliati:\n{}", sbagliati.len(), sbagliati.join("\n"));
    }

    /// Giro 1, SG-e: `==` conta sempre come riempimento; un `=` solo seguito da una virgoletta conta
    /// se la virgoletta chiude quella aperta prima dello schema.
    #[test]
    fn giro_1_sg_e_riempimento_prima_della_virgoletta_che_chiude() {
        let sbagliati = casi_sbagliati(
            &[
                ("'Basic YWxhZGRpbg=='", "'Basic [nascosto]'"),
                ("\"Basic YWxhZGRpbg==\"", "\"Basic [nascosto]\""),
                ("`Basic YWxhZGRpbg==`", "`Basic [nascosto]`"),
                ("'Basic YWxhZGRpbmc='", "'Basic [nascosto]'"),
                ("\"Basic YWxhZGRpbmc=\"", "\"Basic [nascosto]\""),
                ("`Basic YWxhZGRpbmc=`", "`Basic [nascosto]`"),
                ("Basic YWxhZGRpbg==\"", "Basic [nascosto]\""),
                ("Basic abcdefgh=\"x\"", "Basic abcdefgh=\"x\""),
                ("'Basic abcdefgh=\"x\"'", "'Basic abcdefgh=\"x\"'"),
            ],
            false,
        );
        assert!(sbagliati.is_empty(), "{} casi sbagliati:\n{}", sbagliati.len(), sbagliati.join("\n"));
    }

    /// Giro 1, SG-f: password numerica davanti a una `@`, il massimo fra la fine dell'autorità e
    /// quella della riscansione, e l'autorità che ha già una `@`.
    #[test]
    fn giro_1_sg_f_url() {
        let sbagliati = casi_sbagliati(
            &[
                // (1) Sole cifre seguite da `@`: è una password, non una porta.
                ("https://paolo:1234@ha.lan/x", "https://paolo:[nascosto]@ha.lan/x"),
                ("redis://:0000@cache:6379", "redis://:[nascosto]@cache:6379"),
                ("http://ha.lan:8123/x?y=a@b", "http://ha.lan:8123/x?y=a@b"),
                // (3) L'autorità ha già una `@`, con un `:` nella password: l'ultima `@`.
                ("https://u:p:q@h/x?y=a@b", "https://u:[nascosto]@h/x?y=a@b"),
                ("https://u:p@q@h/x", "https://u:[nascosto]@h/x"),
            ],
            false,
        );
        assert!(sbagliati.is_empty(), "{} casi sbagliati:\n{}", sbagliati.len(), sbagliati.join("\n"));
        // (2) Tagliato: la riscansione si ferma alla virgoletta, l'autorità no; vale la più lunga.
        assert_eq!(oscura("usa https://u:p\"x", true), "usa https://u:[nascosto]");
        assert_eq!(oscura("usa https://u:p`x", true), "usa https://u:[nascosto]");
    }

    /// Giro 2, N1: un segreto usato come nome utente in un URL con le credenziali non resta in
    /// chiaro (68d8444 lo nascondeva): vince anche l'inizio più vicino.
    #[test]
    fn giro_2_n1_segreto_come_nome_utente() {
        let jwt = "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.SflKxwRJSMeKKF2QT4fwpMeJf36POk6yJV_adQssw5c";
        let con_jwt = format!("https://{jwt}:x@api.lan/v1");
        let sbagliati = casi_sbagliati(
            &[
                (
                    "git clone https://ghp_abcdefghij1234567890ABCDEFGHIJKL:x-oauth-basic@github.com/o/r",
                    "git clone https://[nascosto]@github.com/o/r",
                ),
                ("https://AKIAIOSFODNN7EXAMPLE:secretpw@s3.lan", "https://[nascosto]@s3.lan"),
                ("https://sk-ant-api03-abcdefghijklmnopqrstuv:x@h", "https://[nascosto]@h"),
                (con_jwt.as_str(), "https://[nascosto]@api.lan/v1"),
                // Un utente qualunque resta.
                ("https://paolo:hunter2@ha.lan", "https://paolo:[nascosto]@ha.lan"),
            ],
            false,
        );
        assert!(sbagliati.is_empty(), "{} casi sbagliati:\n{}", sbagliati.len(), sbagliati.join("\n"));
        let tagliato = oscura("usa https://ghp_abcdefghij1234567890ABCDEFGHIJ:x", true);
        assert_eq!(tagliato, "usa https://[nascosto]");
    }

    /// Giro 2, N2: `oscura` ha un tetto di caratteri. Dal giro 3 il taglio va al primo spazio dopo
    /// `MASSIMO_RICHIESTA`: il frammento corto `ghp_Ab12Ab12`, ora intero, resta (sotto il minimo)
    /// e la coda di 4600 caratteri non c'è.
    #[test]
    fn giro_2_n2_tetto_dei_caratteri() {
        let testo = format!("{} ghp_Ab12Ab12 {}", "x".repeat(MASSIMO_RICHIESTA - 6), "y".repeat(4600));
        assert!(testo.chars().count() > 5000);
        let fuori = oscura(&testo, false);
        assert_eq!(fuori, format!("{} ghp_Ab12Ab12", "x".repeat(MASSIMO_RICHIESTA - 6)));
        // Al tetto esatto il testo è intero: nulla di tagliato, il frammento corto resta.
        let intero = format!("{} ghp_A", "x".repeat(MASSIMO_RICHIESTA - 6));
        assert_eq!(intero.chars().count(), MASSIMO_RICHIESTA);
        assert_eq!(oscura(&intero, false), intero);
    }

    /// Giro 3, N4 / SG-g: il taglio di `oscura` non spezza un segreto a cavallo del carattere
    /// `MASSIMO_RICHIESTA` (la `sk-` generica si nascondeva a 68d8444, spezzata no).
    #[test]
    fn giro_3_taglio_non_spezza_l_esempio() {
        let sk = format!("sk-aB3{}", "x9_-Q".repeat(9));
        assert_eq!(sk.chars().count(), 51);
        let testo = format!("Risposta dall'isola: password={} {sk}", "x".repeat(340));
        assert!(testo.chars().count() > MASSIMO_RICHIESTA);
        for troncato in [false, true] {
            let fuori = oscura(&testo, troncato);
            assert_eq!(fuori, "Risposta dall'isola: password=[nascosto] [nascosto]", "troncato {troncato}");
        }
        let t0 = Instant::now();
        let mut lavori = Lavori::default();
        lavori.inizia("s1", &testo, t0);
        let l = lavori.finisci("s1", Esito::Fatto, "p", t0, istante(giorno(2026, 12, 25), 10, 0, 0)).unwrap();
        assert!(!l.richiesta.contains("sk-") && !l.richiesta.contains("aB3"), "{}", l.richiesta);
    }

    /// Giro 3: una `sk-ant-` (specifica) e una `sk-` generica a cavallo del 400, in un testo lungo:
    /// il taglio va al primo spazio dopo il 400 (entro 128 caratteri) e il segreto intero si nasconde.
    #[test]
    fn giro_3_sk_specifica_e_generica_a_cavallo_del_400() {
        for chiave in [format!("sk-ant-api03-{}", "aB3_".repeat(10)), format!("sk-{}", "aB3_-".repeat(8))] {
            let testo = format!("{} {chiave} dopo {}", "x".repeat(390), "y ".repeat(2500));
            let fuori = oscura(&testo, false);
            assert!(fuori.starts_with(&format!("{} {NASCOSTO}", "x".repeat(390))), "{chiave}: {fuori}");
            assert!(!fuori.contains("aB3"), "{chiave}: {fuori}");
        }
        // Senza uno spazio entro 128 caratteri dopo il 400: taglio a 528, come tagliato.
        let lungo = format!("a {}", "z".repeat(5000));
        assert_eq!(oscura(&lungo, false).chars().count(), MASSIMO_RICHIESTA + 128);
        // Lì il testo vale come tagliato: `ghp_Ab` che arriva al taglio si nasconde anche corto.
        let prefisso = format!("{}-ghp_Ab12Ab12Ab12 fine", "w".repeat(MASSIMO_RICHIESTA + 121));
        assert_eq!(oscura(&prefisso, false), format!("{}-{NASCOSTO}", "w".repeat(MASSIMO_RICHIESTA + 121)));
    }

    /// H1-bis: il tempo di `oscura` sui casi peggiori di 5000 caratteri (le forme che fanno
    /// rileggere il testo: valori lunghi pieni di inizi di forme strutturate, e le tre forme di
    /// H1-bis ripetute). Non c'era un test da copiare (la misura del Task 7 era dal vivo): si lancia
    /// a mano con `cargo test -p assistente tempo_caso_peggiore -- --ignored --nocapture`, e il
    /// tetto largo (1 s) ferma solo un costo fuori misura.
    #[test]
    #[ignore = "misura a mano"]
    fn tempo_caso_peggiore() {
        let lungo = |pezzo: &str, testa: &str| {
            let mut s = testa.to_owned();
            while s.chars().count() + pezzo.chars().count() <= 5000 {
                s.push_str(pezzo);
            }
            s
        };
        let casi = [
            ("valore con eyJ.", lungo("eyJa.", "password=")),
            ("valore con BEGIN", lungo("-----BEGIN ", "password=")),
            ("valore con sk-ant-", lungo("sk-ant-", "token=")),
            ("valore con ://", lungo("a://b:", "password=")),
            ("://a: ripetuto", lungo("://a:", "x")),
            ("URL senza @", lungo("a", "https://u:")),
            ("--token ripetuto", lungo("--token ", "")),
            ("--password \" aperta", lungo("--password \"", "")),
            ("Bearer ripetuto", lungo("Bearer ", "")),
            ("Bearer e un valore lungo", lungo("a", "Bearer ")),
            ("password=Bearer ripetuto", lungo("password=Bearer ", "")),
            ("token1 ripetuto (senza schema)", lungo("token1", "")),
            ("Bearer e token ripetuto (SG-b)", lungo("token1", "Bearer ")),
            ("Bearer e Token_ ripetuto (SG-b)", lungo("Token_", "Bearer 1")),
            ("x://a:/ ripetuto (SG-c)", lungo("x://a:/", "")),
            ("--token=Bearer ripetuto (SG-a)", lungo("--token=Bearer ", "")),
            ("token:-----BEGIN KEY----- ripetuto (N2)", lungo("token:-----BEGIN KEY-----", "")),
            ("password=-----BEGIN KEY----- ripetuto (N2)", lungo("password=-----BEGIN KEY-----", "")),
            ("password=a ripetuto (N2)", lungo("password=a", "")),
        ];
        let mut peggiore = std::time::Duration::ZERO;
        for (nome, testo) in &casi {
            assert!(testo.chars().count() <= 5000 && testo.chars().count() > 4900, "{nome}");
            for troncato in [false, true] {
                let t = Instant::now();
                let _ = oscura(testo, troncato);
                let d = t.elapsed();
                println!("{nome} (troncato {troncato}): {d:?}");
                peggiore = peggiore.max(d);
            }
        }
        println!("caso peggiore: {peggiore:?}");
        assert!(peggiore < std::time::Duration::from_secs(1), "{peggiore:?}");
    }

    #[test]
    fn non_oscura_i_falsi_positivi() {
        for testo in [
            "commit 3f786850e387550fdab836ed7e6dc881de23001b",
            r"C:\Users\paolo\progetto\src\lista.rs",
            "id 123e4567-e89b-12d3-a456-426614174000",
            "chiudi task-1234",
            "installa sk-learn",
            "https://example.com/a?b=c",
            "scrivi a paolo@example.com",
            "cambia la password domani",
            "un token valido",
            "eyJ",
            "-----BEGIN CERTIFICATE----- MIIB -----END CERTIFICATE-----",
            "usa Token::new() qui",
            "un tokenizer=bert",
        ] {
            assert_eq!(oscura(testo, false), testo);
            assert_eq!(oscura(testo, true), testo);
        }
    }

    #[test]
    fn richiesta_oscurata_poi_tagliata() {
        // La chiave occupa i caratteri dal 230° al 270°: tagliata a 240 prima di oscurare, ne
        // resterebbe un pezzo corto in mezzo al testo che nessuna regola nasconderebbe più.
        let chiave = format!("sk-ant-{}", "x".repeat(34));
        let testo = format!("{} {chiave} {}", "a".repeat(228), "b".repeat(129));
        assert_eq!(testo.chars().count(), claude_hook::evento::MASSIMO_RICHIESTA);
        let t0 = Instant::now();
        let mut lavori = Lavori::default();
        lavori.inizia("s1", &testo, t0);
        let l = lavori.finisci("s1", Esito::Fatto, "p", t0, istante(giorno(2026, 12, 16), 10, 0, 0)).unwrap();
        assert!(l.richiesta.contains(NASCOSTO), "{}", l.richiesta);
        assert!(l.richiesta.chars().count() <= TAGLIO_RICHIESTA);
        assert!(!l.richiesta.contains("xxxx"));
        assert!(!l.richiesta.contains("sk-ant"));
    }

    /// Revisione finale H1, m9 (P16): `troncato` si calcola sui caratteri ricevuti, prima della
    /// pulizia. Qui la richiesta arriva tagliata a 400 caratteri, ma una lunga fila di a capo la
    /// pulizia la comprime e il testo pulito (corto, sotto i 240 che si tengono) sembrerebbe
    /// intero: il prefisso di chiave tagliato in fondo resterebbe in chiaro.
    #[test]
    fn troncato_prima_della_pulizia() {
        let (inizio, fine) = ("rinomina la funzione", " e usa questa sk-ant-api03-ab");
        let a_capo = claude_hook::evento::MASSIMO_RICHIESTA - inizio.chars().count() - fine.chars().count();
        let testo = format!("{inizio}{}{fine}", "\n\n".repeat(a_capo / 2) + &"\n".repeat(a_capo % 2));
        assert_eq!(testo.chars().count(), claude_hook::evento::MASSIMO_RICHIESTA);
        assert!(testo_pulito(&testo).chars().count() < TAGLIO_RICHIESTA, "pulito è corto e il taglio non lo tocca");
        let t0 = Instant::now();
        let mut lavori = Lavori::default();
        lavori.inizia("s1", &testo, t0);
        let l = lavori.finisci("s1", Esito::Fatto, "p", t0, istante(giorno(2026, 12, 16), 10, 0, 0)).unwrap();
        assert_eq!(l.richiesta, format!("rinomina la funzione e usa questa {NASCOSTO}"));
        assert!(!l.richiesta.contains("sk-ant"));
    }

    #[test]
    fn tetto_di_100_lavori_e_400_giorni() {
        let base = giorno(2026, 12, 16);
        let mut s = Storico::default();
        for i in 0..105 {
            aggiungi(&mut s, lavoro(istante(base, 10, 0, 0), 1, &format!("p{i}"), Esito::Fatto, "r", &[]));
        }
        assert_eq!(s.lavori.len(), MASSIMO_LAVORI);
        assert_eq!(s.lavori[0].progetto, "p104");
        assert_eq!(s.lavori[99].progetto, "p5");
        assert_eq!(s.totale, 105);
        assert_eq!(s.giorni, vec!["2026-12-16".to_string()]);

        let mut s = Storico::default();
        for i in 0..410 {
            let d = base - chrono::Days::new(409 - i);
            aggiungi(&mut s, lavoro(istante(d, 10, 0, 0), 1, "p", Esito::Fatto, "r", &[]));
        }
        aggiungi(&mut s, lavoro(istante(base, 11, 0, 0), 1, "p", Esito::Fatto, "r", &[]));
        assert_eq!(s.giorni.len(), MASSIMO_GIORNI);
        assert_eq!(s.giorni[0], "2026-12-16");
        assert_eq!(s.giorni[399], (base - chrono::Days::new(399)).format("%Y-%m-%d").to_string());
        let unici: BTreeSet<&String> = s.giorni.iter().collect();
        assert_eq!(unici.len(), s.giorni.len());
        assert_eq!(s.totale, 411);
    }

    #[test]
    fn esiti_e_durata() {
        assert_eq!(Esito::da_evento(TipoEvento::StopFailure, false), Some(Esito::Errore));
        assert_eq!(Esito::da_evento(TipoEvento::StopFailure, true), Some(Esito::Errore));
        assert_eq!(Esito::da_evento(TipoEvento::Stop, true), Some(Esito::Domanda));
        assert_eq!(Esito::da_evento(TipoEvento::Stop, false), Some(Esito::Fatto));
        assert_eq!(Esito::da_evento(TipoEvento::UserPromptSubmit, false), None);

        let t0 = Instant::now();
        let fine = istante(giorno(2026, 12, 16), 15, 12, 40);
        let mut lavori = Lavori::default();
        lavori.inizia("s1", "fai la paginazione", t0);
        for i in 0..25 {
            lavori.file("s1", &format!("f{i:02}.rs"));
            lavori.file("s1", "f00.rs");
        }
        // Un file di una sessione senza lavoro non crea nulla.
        lavori.file("altra", "x.rs");
        let l = lavori.finisci("s1", Esito::Domanda, "my-shop", t0 + Duration::from_secs(252), fine).unwrap();
        assert_eq!(l.durata_s, 252);
        assert_eq!(l.esito, Esito::Domanda);
        assert_eq!(l.progetto, "my-shop");
        assert_eq!(l.richiesta, "fai la paginazione");
        assert_eq!(l.fine, "2026-12-16T15:12:40+01:00");
        assert_eq!(l.file.len(), MASSIMO_FILE_PER_LAVORO);
        let unici: BTreeSet<&String> = l.file.iter().collect();
        assert_eq!(unici.len(), l.file.len());
        // Senza `inizia` (o già finito): nessun lavoro (D25).
        assert_eq!(lavori.finisci("s1", Esito::Fatto, "my-shop", t0, fine), None);
        assert_eq!(lavori.finisci("mai", Esito::Fatto, "my-shop", t0, fine), None);
        assert_eq!(lavori.in_corso(), 0);

        for i in 0..17u64 {
            lavori.inizia(&format!("s{i}"), "x", t0 + Duration::from_secs(i));
        }
        assert_eq!(lavori.in_corso(), MASSIMO_IN_CORSO);
        // Esce il più vecchio.
        assert_eq!(lavori.finisci("s0", Esito::Fatto, "p", t0, fine), None);
        assert!(lavori.finisci("s16", Esito::Fatto, "p", t0 + Duration::from_secs(20), fine).is_some());
        lavori.togli("s1");
        assert_eq!(lavori.finisci("s1", Esito::Fatto, "p", t0, fine), None);
        lavori.svuota();
        assert_eq!(lavori.in_corso(), 0);
    }

    #[test]
    fn file_rotto_o_enorme() {
        assert_eq!(leggi(&vec![b' '; 2 * 1024 * 1024]), Letto::Rotto);
        assert_eq!(leggi(b"["), Letto::Rotto);
        assert_eq!(leggi(b"42"), Letto::Rotto);
        assert_eq!(leggi(b""), Letto::Vuoto);
        let j = json!({ "formato": 1, "totale": 3, "giorni": ["2026-12-16"], "lavori": [
            json_lavoro(json!(252), "fatto"), json_lavoro(json!("x"), "fatto"), json_lavoro(json!(9), "boh"),
            { "fine": "ieri", "durata_s": 1, "progetto": "p", "esito": "fatto", "richiesta": "r", "file": [] }
        ] });
        let Letto::Pieno(s) = leggi(j.to_string().as_bytes()) else { panic!("non pieno") };
        assert_eq!(s.lavori.len(), 1);
        assert_eq!(s.lavori[0].durata_s, 252);
        assert_eq!(s.totale, 3);
        assert_eq!(leggi(json!({ "formato": 2 }).to_string().as_bytes()), Letto::Futuro);
        assert_eq!(leggi(json!({ "formato": 2, "lavori": "x" }).to_string().as_bytes()), Letto::Futuro);
    }

    #[test]
    fn versione_futura_conserva_i_campi() {
        let mut vecchio = json_lavoro(json!(5), "errore");
        vecchio["nuovo"] = json!({ "x": [1, "due"] });
        let j = json!({ "formato": 1, "totale": 1, "giorni": ["2026-12-15"], "futuro": { "a": [1, 2] }, "lavori": [vecchio] });
        let Letto::Pieno(mut s) = leggi(j.to_string().as_bytes()) else { panic!("non pieno") };
        aggiungi(&mut s, lavoro(istante(giorno(2026, 12, 16), 9, 0, 0), 1, "p", Esito::Fatto, "r", &[]));
        let v = serde_json::to_value(&s).unwrap();
        assert_eq!(v["futuro"], json!({ "a": [1, 2] }));
        assert_eq!(v["lavori"][1]["nuovo"], json!({ "x": [1, "due"] }));
        assert_eq!(v["totale"], json!(2));
        assert_eq!(v["giorni"], json!(["2026-12-16", "2026-12-15"]));
        // Riletto, resta uguale.
        let Letto::Pieno(riletto) = leggi(v.to_string().as_bytes()) else { panic!("non pieno") };
        assert_eq!(riletto, s);
    }

    #[test]
    fn numeri_e_giorni_di_fila() {
        let oggi = giorno(2026, 12, 18);
        let ieri = giorno(2026, 12, 17);
        let altro = giorno(2026, 12, 16);
        let con_giorni = |g: &[NaiveDate]| Storico {
            giorni: g.iter().map(|d| d.format("%Y-%m-%d").to_string()).collect(),
            ..Storico::default()
        };
        assert_eq!(numeri(&con_giorni(&[oggi, ieri, altro]), oggi).di_fila, 3);
        assert_eq!(numeri(&con_giorni(&[ieri, altro]), oggi).di_fila, 2);
        assert_eq!(numeri(&con_giorni(&[oggi, altro]), oggi).di_fila, 1);
        assert_eq!(numeri(&con_giorni(&[altro]), oggi).di_fila, 0);
        assert_eq!(numeri(&con_giorni(&[]), oggi).di_fila, 0);

        let mut s = Storico::default();
        aggiungi(&mut s, lavoro(istante(ieri, 23, 59, 0), 1, "p", Esito::Fatto, "r", &[]));
        aggiungi(&mut s, lavoro(istante(oggi, 0, 5, 0), 1, "p", Esito::Fatto, "r", &[]));
        let n = numeri(&s, oggi);
        assert_eq!(n, Numeri { totale: 2, oggi: 1, di_fila: 2 });

        assert_eq!(sintesi(&Numeri { totale: 128, oggi: 7, di_fila: 5 }), "128 lavori finiti · 7 oggi · 5 giorni di fila");
        assert_eq!(sintesi(&Numeri { totale: 1, oggi: 1, di_fila: 1 }), "1 lavoro finito · 1 oggi · 1 giorno di fila");
        assert_eq!(sintesi(&Numeri { totale: 0, oggi: 0, di_fila: 0 }), "0 lavori finiti · 0 oggi · 0 giorni di fila");
    }

    #[test]
    fn righe_per_giorno_e_ricerca() {
        let oggi = giorno(2026, 12, 20);
        let ieri = giorno(2026, 12, 19);
        let venerdi = giorno(2026, 12, 18);
        let mut s = Storico::default();
        aggiungi(&mut s, lavoro(istante(venerdi, 11, 2, 0), 570, "my-shop", Esito::Errore, "Rifai la cache", &[]));
        aggiungi(&mut s, lavoro(istante(ieri, 18, 40, 0), 125, "docs", Esito::Fatto, "Scrivi il README", &[]));
        aggiungi(&mut s, lavoro(istante(oggi, 14, 31, 0), 48, "api-server", Esito::Domanda, "Sistema il login", &[]));
        aggiungi(
            &mut s,
            lavoro(
                istante(oggi, 15, 8, 0),
                252,
                "my-shop",
                Esito::Fatto,
                "Aggiungi la paginazione alla lista",
                &["lista.rs", "lista_test.rs", "a.rs", "b.rs"],
            ),
        );
        let r = righe(&s, "", oggi);
        assert_eq!(r.len(), 7);
        let intestazioni: Vec<String> = r.iter().filter(|x| x.parola == "giorno").map(|x| x.nome.to_string()).collect();
        assert_eq!(intestazioni, ["OGGI", "IERI", "VEN 18 DIC"]);
        assert!(r.iter().filter(|x| x.parola == "giorno").all(|x| x.id.is_empty()));
        assert!(r.iter().filter(|x| x.parola != "giorno").all(|x| !x.id.is_empty()));

        let primo = &r[1];
        assert_eq!(primo.nome, "my-shop");
        assert_eq!(primo.chi, "^^");
        assert_eq!(primo.cosa, "15:08");
        assert_eq!(primo.valore, "4:12");
        assert_eq!(primo.parola, "Fatto");
        assert_eq!(primo.tono, TonoModuloUi::Fatto);
        assert_eq!(primo.d1.valore, "my-shop · fatto · 4 min 12 s");
        assert_eq!(primo.d2.valore, "oggi alle 15:08");
        assert_eq!(primo.d3.etichetta, "FILE");
        assert_eq!(primo.d3.valore, "lista.rs · lista_test.rs · +2");
        assert_eq!(primo.sotto, "«Aggiungi la paginazione alla lista»");
        assert_eq!(primo.azione_id, COPIA);
        assert_eq!(primo.azione_testo, "Copia richiesta");
        assert_eq!(primo.voce, "");
        assert_eq!(primo.attesa, -1);
        assert!(primo.narratore.contains("fatto"), "{}", primo.narratore);
        assert!(primo.narratore.contains("my-shop"));
        assert_eq!(r[2].chi, "?");
        assert_eq!(r[2].parola, "Domanda");
        assert_eq!(r[2].valore, "0:48");
        assert_eq!(r[4].d2.valore, "ieri alle 18:40");
        assert_eq!(r[6].chi, "!");
        assert_eq!(r[6].tono, TonoModuloUi::Errore);
        assert_eq!(r[6].d3, crate::CampoDettaglioUi::default());

        let trovate = righe(&s, "PAGIN", oggi);
        assert_eq!(trovate.len(), 2);
        assert_eq!(trovate[0].nome, "OGGI");
        assert_eq!(trovate[1].sotto, "«Aggiungi la paginazione alla lista»");
        let docs = righe(&s, " docs ", oggi);
        let nomi: Vec<String> = docs.iter().map(|x| x.nome.to_string()).collect();
        assert_eq!(nomi, ["IERI", "docs"]);
        assert!(righe(&s, "zzz", oggi).is_empty());
    }

    #[test]
    fn debug_senza_testi() {
        let mut l = lavoro(
            istante(giorno(2026, 12, 16), 9, 0, 0),
            3,
            "PROGETTO",
            Esito::Fatto,
            "una RICHIESTA",
            &["nomefile.rs"],
        );
        l.extra.insert("futuro".into(), json!("SEGRETO"));
        let mut s = Storico::default();
        aggiungi(&mut s, l.clone());
        s.extra.insert("chiave".into(), json!({ "x": "SEGRETO" }));
        let mut lavori = Lavori::default();
        lavori.inizia("sessione-SEGRETA", "una RICHIESTA", Instant::now());
        lavori.file("sessione-SEGRETA", "nomefile.rs");
        for testo in [
            format!("{l:?}"),
            format!("{l:#?}"),
            format!("{s:?}"),
            format!("{s:#?}"),
            format!("{lavori:?}"),
            format!("{lavori:#?}"),
            format!("{:?}", Letto::Pieno(s.clone())),
        ] {
            for vietato in ["PROGETTO", "RICHIESTA", "nomefile", "SEGRETO", "SEGRETA", "futuro", "chiave"] {
                assert!(!testo.contains(vietato), "{vietato} in {testo}");
            }
        }
        // I conteggi ci sono.
        assert!(format!("{s:?}").contains("lavori: 1"), "{s:?}");
    }

    #[test]
    fn formato_scritto() {
        let mut s = Storico::default();
        assert_eq!(s.formato, 0);
        aggiungi(&mut s, lavoro(istante(giorno(2026, 12, 16), 9, 0, 0), 1, "p", Esito::Fatto, "r", &[]));
        assert_eq!(s.formato, FORMATO);
        assert_eq!(serde_json::to_value(&s).unwrap()["formato"], json!(1));
    }
}
