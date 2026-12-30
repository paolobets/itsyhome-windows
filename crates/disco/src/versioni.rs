//! Le versioni dello stesso file, riconosciute dal nome: «documento v2», «documento def», «documento (1)».
//!
//! Solo logica: qui non si apre e non si legge niente. È una segnalazione, non una prova: che uno sia la
//! versione dell'altro, e qual è l'ultima, lo decide chi usa isola.
//!
//! Limiti noti:
//! - i segni attaccati al nome (`EsempioV2`) non si vedono, né quelli in testa (`Copia di documento`);
//! - una data da sola non è un segno: «elenco 2026-11-01» ed «elenco 2026-12-01» sono documenti diversi, come le
//!   scansioni (`Scan_20261201`). Si toglie solo se prima di lei nel nome ce n'è un altro («documento v2 2026-12-29»).
//!   Così non si vedono le versioni distinte solo dalla data;
//! - documenti periodici che hanno anche un altro segno risultano invece versioni: «verbale def 2026-11-01» e «verbale
//!   def 2026-12-01» danno tutti e due «verbale»;
//! - una serie numerata («Figura (1)», «Figura (2)») non è fatta di versioni, ma se nella cartella c'è anche
//!   «Figura», o «Figura v2», non si distingue dalle copie di un file ed esce tutta;
//! - i file delle ultime 24 ore la [visita](crate::scorri) non li dà: il più recente di un gruppo può non essere
//!   l'ultima versione;
//! - l'estensione è ciò che segue l'ultimo punto: `documento.v2` è un file di tipo `v2`, e in `nome v2.tar.gz`
//!   il segno non è in fondo.

use std::collections::BTreeMap;
use std::path::Path;

use disco_protocollo::Gruppo;

use crate::doppioni::gruppo;
use crate::impronte::Impronta;
use crate::scorri::Trovato;

/// Ciò che può stare prima di un segno. In fondo al nome non conta: «nota_» sta con «nota_ v2».
const SEPARATORI: [char; 5] = [' ', '-', '_', '.', '('];
/// I segni che sono parole, solo intere, se la richiesta non ne porta di sue.
const PAROLE: [&str; 7] = ["copia", "copy", "def", "definitivo", "finale", "ok", "bozza"];
/// Le cifre di un `(n)`: con quattro è più facile un anno, «tabella (2025)».
const CIFRE_FRA_PARENTESI: usize = 3;
/// Fuori da questi anni un numero di 8 cifre è quasi sempre un codice, non una data.
const ANNI: std::ops::RangeInclusive<u32> = 1900..=2099;

/// Le parole che indicano una versione: dipendono dalla lingua di chi usa isola.
pub struct Parole(Vec<String>);

impl Parole {
    /// Quelle della richiesta al posto di quelle di serie, che valgono se lì non ce n'è nessuna. Maiuscole e spazi
    /// intorno non contano.
    pub fn da(richieste: &[String]) -> Self {
        let sue: Vec<String> = richieste.iter().map(|p| p.trim().to_lowercase()).filter(|p| !p.is_empty()).collect();
        Self(if sue.is_empty() { PAROLE.map(str::to_owned).to_vec() } else { sue })
    }
}

/// Un segno in fondo a un nome.
#[derive(Clone, Copy, PartialEq)]
enum Segno {
    /// `(n)`.
    Numero,
    /// Una data, anche fra parentesi: da sola non basta.
    Data,
    Altro,
}

/// Quali segni di versione aveva un nome.
#[derive(Clone, Copy, PartialEq)]
enum Segni {
    Nessuno,
    /// Solo `(n)`: una copia, oppure uno di una serie.
    SoloNumeri,
    Altri,
}

/// Il nome in minuscolo senza i segni di versione e i separatori in fondo, e se è stato tolto almeno un segno.
///
/// Un segno è `(n)` fino a 3 cifre, `v2`, `v2.1`, `rev3` o una delle `parole`, oppure segni chiusi fra parentesi:
/// «(v2 def)». Una data (`aaaa-mm-gg`, `gg-mm-aaaa`, `aaaammgg`) lo è solo se prima di lei ce n'è un altro: «nota v2
/// 2026-12-29» dà «nota», ma «nota 2026-12-29 v2» dà «nota 2026-12-29», così non sta con quella di un altro giorno.
/// Un numero nudo non lo è: «IMG_0001», «elenco 3». Prima ci vuole un separatore, e l'inizio del nome non lo è: «bozza» resta «bozza», così sta
/// con «bozza v2». `(n)` porta il suo, la parentesi: vale anche attaccato, «lista(1)», e da solo.
pub fn radice_del_nome(nome_senza_estensione: &str, parole: &Parole) -> (String, bool) {
    let minuscolo = nome_senza_estensione.to_lowercase();
    let (radice, segni) = togli_segni(&minuscolo, parole);
    (radice.to_owned(), segni != Segni::Nessuno)
}

/// Ciò che resta tolti i segni e i separatori in fondo, e quali segni erano, date escluse.
///
/// Ogni passo guarda solo ciò che toglie, più una volta sola ciò che lo ferma: il tempo cresce con la
/// lunghezza del nome, non col suo quadrato.
fn togli_segni<'a>(nome: &'a str, parole: &Parole) -> (&'a str, Segni) {
    let mut radice = nome.trim_end_matches(SEPARATORI);
    let mut segni = Segni::Nessuno;
    // Può stare più indietro di `radice`: le date in mezzo si tolgono solo se prima c'è un altro segno.
    let mut resto = radice;
    while let Some((prima, segno)) = togli_un_segno(resto, parole) {
        resto = prima.trim_end_matches(SEPARATORI);
        if segno != Segno::Data {
            radice = resto;
            segni = if segno == Segno::Numero && segni != Segni::Altri { Segni::SoloNumeri } else { Segni::Altri };
        }
    }
    (radice, segni)
}

/// Ciò che precede il segno con cui finisce `s`, e quale segno è.
fn togli_un_segno<'a>(s: &'a str, parole: &Parole) -> Option<(&'a str, Segno)> {
    if let Some(aperta) = s.strip_suffix(')') {
        let (prima, dentro) = aperta.rsplit_once('(')?;
        if cifre(dentro) && dentro.len() <= CIFRE_FRA_PARENTESI {
            return Some((prima, Segno::Numero));
        }
        if e_una_data(dentro) {
            return Some((prima, Segno::Data));
        }
        // Le parentesi una dentro l'altra non sono un segno: così la ricorsione è di un passo solo.
        let segno = !dentro.contains(')') && matches!(togli_segni(&aperta[prima.len()..], parole), ("", Segni::Altri));
        return segno.then_some((prima, Segno::Altro));
    }
    if let Some(prima) = senza_data(s) {
        return Some((prima, Segno::Data));
    }
    let prima = senza_numero_di_versione(s).or_else(|| parole.0.iter().find_map(|p| staccato(s.strip_suffix(p.as_str())?)));
    prima.map(|p| (p, Segno::Altro))
}

/// `prima`, se finisce con un separatore o una parentesi chiusa, «(pippo)v2»: ciò che la segue sta da sé.
fn staccato(prima: &str) -> Option<&str> {
    (prima.ends_with(SEPARATORI) || prima.ends_with(')')).then_some(prima)
}

fn cifre(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

/// Toglie `v2`, `v2.1.3`, `rev3`.
fn senza_numero_di_versione(s: &str) -> Option<&str> {
    let prima = s.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.');
    let numero = &s[prima.len()..];
    if cifre(numero) {
        if let Some(prima) = prima.strip_suffix("rev") {
            return staccato(prima);
        }
    }
    numero.split('.').all(cifre).then(|| prima.strip_suffix('v')).flatten().and_then(staccato)
}

fn senza_data(s: &str) -> Option<&str> {
    [10, 8].into_iter().find_map(|lunga| {
        // `None` anche se il taglio cadrebbe a metà di un carattere.
        let (prima, data) = s.split_at_checked(s.len().checked_sub(lunga)?)?;
        e_una_data(data).then_some(prima).and_then(staccato)
    })
}

/// `aaaa-mm-gg`, `gg-mm-aaaa` o `aaaammgg`, di un giorno che esiste.
fn e_una_data(s: &str) -> bool {
    let pezzi: Vec<&str> = s.split('-').collect();
    let (anno, mese, giorno) = match pezzi[..] {
        [a, m, g] if (a.len(), m.len(), g.len()) == (4, 2, 2) => (a, m, g),
        [g, m, a] if (g.len(), m.len(), a.len()) == (2, 2, 4) => (a, m, g),
        [tutto] if tutto.len() == 8 && cifre(tutto) => (&tutto[..4], &tutto[4..6], &tutto[6..]),
        _ => return false,
    };
    // `parse` da solo accetterebbe anche «+026».
    let numero = |s: &str| if cifre(s) { s.parse::<u32>().ok() } else { None };
    let (Some(anno), Some(mese), Some(giorno)) = (numero(anno), numero(mese), numero(giorno)) else { return false };
    let bisestile = anno % 4 == 0 && (anno % 100 != 0 || anno % 400 == 0);
    let giorni = match mese {
        2 => 28 + u32::from(bisestile),
        4 | 6 | 9 | 11 => 30,
        1..=12 => 31,
        _ => return false,
    };
    ANNI.contains(&anno) && (1..=giorni).contains(&giorno)
}

/// Ciò che i file di un gruppo hanno in comune: cartella, estensione e radice.
type Chiave<'a> = (Option<&'a Path>, Option<String>, String);

/// I gruppi di file che dal nome sembrano versioni l'uno dell'altro: stessa cartella, stessa estensione,
/// stessa [radice](radice_del_nome) non vuota, almeno un segno tolto, e contenuto non tutto identico (quelli
/// sono [doppioni](crate::doppioni)). Se il solo segno è `(n)` serve anche il file senza: «lista» e «lista (1)»
/// sì, «Figura (1)» e «Figura (2)» sono una serie.
///
/// Va chiamata una volta per cartella, coi file di quella: tutto il disco insieme costerebbe memoria per ogni
/// file. Se ne arrivano di cartelle diverse, comunque, non finiscono nello stesso gruppo.
///
/// In ogni gruppo prima il più recente, a parità di data in ordine di percorso. `byte_recuperabili` è la somma
/// di tutti gli altri, anche se fra loro ce ne sono di identici. I gruppi sono in ordine di cartella,
/// estensione e radice, coi soli primi [`FILE_PER_GRUPPO`](disco_protocollo::FILE_PER_GRUPPO) file; quanti sono gli
/// altri si aggiunge a `fuori`. Il tetto dei gruppi tocca applicarlo a chi chiama, con
/// [`entro_i_tetti`](crate::doppioni::entro_i_tetti).
///
/// `impronte` dà lo SHA-256 di tutto il contenuto, mai quello parziale. Si chiede solo per i gruppi già
/// formati i cui file hanno tutti la stessa dimensione, e si smette alla prima che manca o che è diversa.
/// `None` = non si sa, e allora non si dichiarano identici: il gruppo resta.
///
/// Chi chiama può quindi passare `&|_| None` quando le impronte non ci sono ancora, come durante la visita, o
/// non vuole aprire file: è solo una segnalazione. Cambia che le copie tutte identiche («lista», «lista (1)»)
/// escono anche come versioni, oltre che come doppioni; sotto la soglia dei doppioni, solo come versioni. Non
/// va bene per una proposta che dica «contenuto diverso».
pub fn versioni(file: &[Trovato], parole: &Parole, impronte: &dyn Fn(&Trovato) -> Option<Impronta>, fuori: &mut u64) -> Vec<Gruppo> {
    // Una mappa ordinata: l'esito non dipende dall'ordine d'arrivo.
    let mut simili: BTreeMap<Chiave, (Vec<Segni>, Vec<&Trovato>)> = BTreeMap::new();
    for t in file {
        // Un nome non Unicode la visita non lo dà.
        let Some(nome) = t.percorso.file_stem().and_then(|n| n.to_str()) else { continue };
        let minuscolo = nome.to_lowercase();
        let (radice, suoi) = togli_segni(&minuscolo, parole);
        if radice.is_empty() {
            continue;
        }
        let estensione = t.percorso.extension().map(|e| e.to_string_lossy().to_lowercase());
        let (segni, gruppo) = simili.entry((t.percorso.parent(), estensione, radice.to_owned())).or_default();
        segni.push(suoi);
        gruppo.push(t);
    }
    let mut fatti = Vec::new();
    for (segni, mut g) in simili.into_values() {
        let ci_sono = |s| segni.contains(&s);
        let versioni = ci_sono(Segni::Altri) || ci_sono(Segni::SoloNumeri) && ci_sono(Segni::Nessuno);
        if !versioni || g.len() < 2 {
            continue;
        }
        g.sort_by(|a, b| b.modificato.cmp(&a.modificato).then_with(|| a.percorso.cmp(&b.percorso)));
        if !tutti_identici(&g, impronte) {
            let recuperabili = g[1..].iter().fold(0_u64, |somma, t| somma.saturating_add(t.byte));
            // Senza impronte: di solito non se n'è chiesta nessuna, o non di tutti.
            fatti.push(gruppo(g.into_iter(), recuperabili, None, fuori));
        }
    }
    fatti
}

/// Vero solo se è certo. I file vuoti sono uguali senza chiederlo.
fn tutti_identici(g: &[&Trovato], impronte: &dyn Fn(&Trovato) -> Option<Impronta>) -> bool {
    let (primo, altri) = (g[0], &g[1..]);
    altri.iter().all(|t| t.byte == primo.byte)
        && (primo.byte == 0 || impronte(primo).is_some_and(|i| altri.iter().all(|t| impronte(t) == Some(i))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::time::Duration;

    use crate::prove::data;
    use disco_protocollo::Nuvola;

    /// Con le parole di serie.
    fn radice_del_nome(nome: &str) -> (String, bool) {
        super::radice_del_nome(nome, &Parole::da(&[]))
    }

    /// Per i gruppi che stanno nel tetto dei file.
    fn versioni(file: &[Trovato], impronte: &dyn Fn(&Trovato) -> Option<Impronta>) -> Vec<Gruppo> {
        let mut fuori = 0;
        let g = super::versioni(file, &Parole::da(&[]), impronte, &mut fuori);
        assert_eq!(fuori, 0);
        g
    }

    /// Oltre il tetto restano i più recenti, e il peso è quello del gruppo intero.
    #[test]
    fn tagliate_oltre_il_tetto() {
        let nomi: Vec<String> = (0..103).map(|n| format!("c/nota v{n}.txt")).chain(["c/altro.txt".into(), "c/altro v2.txt".into()]).collect();
        let f = diversi(&nomi.iter().map(String::as_str).collect::<Vec<_>>());
        let mut fuori = 7;
        let g = super::versioni(&f, &Parole::da(&[]), &|_| None, &mut fuori);
        assert_eq!(g.iter().map(|g| g.file.len()).collect::<Vec<_>>(), [2, 100]);
        assert!(g[1].file.iter().zip(&nomi).all(|(f, n)| f.percorso == *n));
        assert_eq!(g[1].byte_recuperabili, (2..=103).sum::<u64>());
        assert_eq!(fuori, 7 + 3, "si aggiunge");
    }

    /// Un file inventato, modificato `ore` dopo [`data`]. Le barre dritte valgono su tutti i sistemi.
    fn file(percorso: &str, byte: u64, ore: u64) -> Trovato {
        Trovato { percorso: percorso.into(), byte, modificato: data() + Duration::from_secs(ore * 3600), nuvola: Nuvola::No, nascosto: false }
    }

    /// File tutti di dimensioni diverse, il primo è il più recente.
    fn diversi(percorsi: &[&str]) -> Vec<Trovato> {
        percorsi.iter().zip(1..).map(|(p, i)| file(p, i, 1000 - i)).collect()
    }

    fn percorsi(g: &[Gruppo]) -> Vec<Vec<&str>> {
        g.iter().map(|g| g.file.iter().map(|f| f.percorso.as_str()).collect()).collect()
    }

    /// Per i gruppi in cui nessuna impronta serve.
    fn mai(_: &Trovato) -> Option<Impronta> {
        panic!("impronta chiesta senza bisogno")
    }

    fn nessun_gruppo(nomi: &[&str]) {
        assert_eq!(percorsi(&versioni(&diversi(nomi), &mai)), Vec::<Vec<&str>>::new(), "{nomi:?}");
    }

    fn un_gruppo(nomi: &[&str]) {
        assert_eq!(percorsi(&versioni(&diversi(nomi), &mai)), [nomi]);
    }

    #[test]
    fn radici_a_tabella() {
        for (nome, radice, tolto) in [
            // Dal piano.
            ("lista spesa (1)", "lista spesa", true),
            ("Documento_v2", "documento", true),
            ("Documento v2 def", "documento", true),
            ("Foglio PIPPO - Copia", "foglio pippo", true),
            ("modulo 2026-12-29", "modulo 2026-12-29", false),
            ("IMG_0001", "img_0001", false),
            ("elenco 3", "elenco 3", false),
            ("(1)", "", true),
            ("indefinito", "indefinito", false),
            // Ogni segno e ogni separatore.
            ("a rev3", "a", true),
            ("a copy", "a", true),
            ("a.definitivo", "a", true),
            ("a-finale", "a", true),
            ("a_OK", "a", true),
            ("a bozza", "a", true),
            ("a 29-12-2026", "a 29-12-2026", false),
            ("a_20261229", "a_20261229", false),
            // Una data conta solo se prima c'è un altro segno; se non è una data, ferma anche quello.
            ("a v2 2026-12-29", "a", true),
            ("a def 29-12-2026", "a", true),
            ("a_bozza_20261229", "a", true),
            ("a v2 (2026-12-29)", "a", true),
            ("a (v2 2026-12-29)", "a", true),
            ("a v2 2028-02-29", "a", true),
            ("a v2 2000-02-29", "a", true),
            ("a v2 19000101", "a", true),
            ("a v2 20991231", "a", true),
            ("a v2 21000101", "a v2 21000101", false),
            ("a (1) 2026-12-29", "a", true),
            ("a v2 2026-12-29 2026-12-30", "a", true),
            ("a 2026-12-29 v2", "a 2026-12-29", true),
            ("a 2026-12-29 (1)", "a 2026-12-29", true),
            ("a (2026-12-29) (1)", "a (2026-12-29)", true),
            ("a v2 2026-12-29 v3", "a", true),
            ("a 2026-12-29 _", "a 2026-12-29", false),
            // Parentesi: `(n)` si separa da sé, e fra parentesi vale ogni segno.
            ("a(1)", "a", true),
            ("a (1) (2)", "a", true),
            ("(1) (2)", "", true),
            ("a (v2)", "a", true),
            ("a (v2 def)", "a", true),
            ("a (2026-12-29)", "a (2026-12-29)", false),
            ("a (pippo) v2", "a (pippo)", true),
            ("a (pippo)v2", "a (pippo)", true),
            ("a (pippo)", "a (pippo)", false),
            ("a (pippo v2)", "a (pippo v2)", false),
            ("a (1", "a (1", false),
            ("a (v2", "a", true),
            ("a 1)", "a 1)", false),
            ("a v2)", "a v2)", false),
            ("a ()", "a ()", false),
            ("a ((1))", "a ((1))", false),
            (")(", ")", false),
            // Un numero lungo fra parentesi è un anno o un codice.
            ("a (12)", "a", true),
            ("a (123)", "a", true),
            ("a (1234)", "a (1234)", false),
            ("Tabella (2025)", "tabella (2025)", false),
            ("Tabella (2025) (1)", "tabella (2025)", true),
            // Versioni.
            ("a v2.1.3", "a", true),
            ("a v", "a v", false),
            ("a v.2", "a v.2", false),
            ("a v2..3", "a v2..3", false),
            ("a v2b", "a v2b", false),
            ("a rev", "a rev", false),
            ("a rev2.1", "a rev2.1", false),
            ("a 2.1", "a 2.1", false),
            ("EsempioV2", "esempiov2", false),
            // Solo parole intere, e non all'inizio del nome.
            ("undef", "undef", false),
            ("a facebook", "a facebook", false),
            ("a finale2", "a finale2", false),
            ("def", "def", false),
            ("Bozza def", "bozza", true),
            ("v2", "v2", false),
            ("2026-12-29", "2026-12-29", false),
            ("2026-12-29 v2", "2026-12-29", true),
            ("- v2", "", true),
            // Date che non sono date.
            ("a 2026-13-45", "a 2026-13-45", false),
            ("a 2026-02-29", "a 2026-02-29", false),
            ("a 2028-02-29", "a 2028-02-29", false),
            ("a 2000-02-29", "a 2000-02-29", false),
            ("a 1900-02-29", "a 1900-02-29", false),
            ("a 2026-04-31", "a 2026-04-31", false),
            ("a 2026-00-10", "a 2026-00-10", false),
            ("a 2026-10-00", "a 2026-10-00", false),
            ("a 12-29-2026", "a 12-29-2026", false),
            ("a 99999999", "a 99999999", false),
            ("a 12345678", "a 12345678", false),
            ("a 10450312", "a 10450312", false),
            ("a 0000-01-01", "a 0000-01-01", false),
            ("a 18991231", "a 18991231", false),
            ("a 19000101", "a 19000101", false),
            ("a 20991231", "a 20991231", false),
            ("a 21000101", "a 21000101", false),
            ("a 120261229", "a 120261229", false),
            ("a 2026-1229", "a 2026-1229", false),
            ("a 2026-+1-29", "a 2026-+1-29", false),
            // I separatori in fondo se ne vanno sempre: «nota_» sta con «nota_ v2».
            ("a - v2 _", "a", true),
            ("nota_ v2", "nota", true),
            ("nota_", "nota", false),
            ("a (", "a", false),
            ("_", "", false),
            ("", "", false),
            // Mai a metà di un carattere.
            ("Città è v2", "città è", true),
            ("PERÙ (1)", "perù", true),
            ("a è26-12-29", "a è26-12-29", false),
            ("aèèèèè", "aèèèèè", false),
            ("a é0261229", "a é0261229", false),
            ("a 日本語", "a 日本語", false),
            ("日本語 copia", "日本語", true),
            ("a ２", "a ２", false),
            ("a v２", "a v２", false),
        ] {
            assert_eq!(radice_del_nome(nome), (radice.to_owned(), tolto), "{nome:?}");
        }
    }

    /// Lunghi abbastanza che un tempo quadratico non passi inosservato: la prova, che dura pochi secondi, non
    /// finirebbe in un'attesa ragionevole. Nessun cronometro: fallirebbe da sola su un PC occupato.
    #[test]
    fn nomi_lunghissimi() {
        const TANTI: usize = 200_000;
        for segno in [" (1)", " v2", " def", " v2 2026-12-29", " (v2)", "(1)"] {
            // Niente `assert_eq!`: stamperebbe i nomi.
            assert!(radice_del_nome(&format!("a{}", segno.repeat(TANTI))) == ("a".to_owned(), true), "{segno}");
        }
        // Tante date e nessun altro segno: si guardano tutte, ma non se ne toglie nessuna.
        for data in [" 2026-12-29", " (2026-12-29)"] {
            let nome = format!("a{}", data.repeat(TANTI));
            assert!(radice_del_nome(&nome) == (nome.clone(), false), "{data}");
            assert!(radice_del_nome(&format!("{nome} v2")) == (nome, true), "{data}");
        }
        for pezzo in ["(", ")", "()", "(v2", "v2)", "1", "1.", " ", "è", "a "] {
            let nome = format!("a{}è", pezzo.repeat(TANTI));
            assert!(radice_del_nome(&nome) == (nome.clone(), false), "{pezzo}");
            // Un segno in fondo c'è o no secondo il pezzo: qui conta solo che finisca.
            radice_del_nome(&format!("a{}", pezzo.repeat(TANTI)));
            radice_del_nome(&format!("a ({})", pezzo.repeat(TANTI)));
        }
    }

    #[test]
    fn foto_di_fila_non_sono_versioni() {
        nessun_gruppo(&["c/IMG_0001.jpg", "c/IMG_0002.jpg"]);
        nessun_gruppo(&["c/IMG_20261201_101500.jpg", "c/IMG_20261202_101500.jpg"]);
        // La copia di una foto ritoccata sì, ma solo con la sua.
        assert_eq!(
            percorsi(&versioni(&diversi(&["c/IMG_0001 (1).jpg", "c/IMG_0002.jpg", "c/IMG_0001.jpg"]), &mai)),
            [["c/IMG_0001 (1).jpg", "c/IMG_0001.jpg"]]
        );
    }

    #[test]
    fn data_da_sola_non_e_versione() {
        nessun_gruppo(&["c/elenco 2026-12-01.pdf", "c/elenco 2026-11-01.pdf"]);
        nessun_gruppo(&["c/elenco 2026-12-01.pdf", "c/elenco.pdf"]);
        nessun_gruppo(&["c/Scan_20261202.pdf", "c/Scan_20261201.pdf"]);
        nessun_gruppo(&["c/elenco 2026-12-01 v2.pdf", "c/elenco 2026-11-01 v3.pdf"]);
        // La data non fa sembrare versioni una serie numerata.
        nessun_gruppo(&["c/Figura 2026-06-01 (2).jpg", "c/Figura 2026-06-01 (1).jpg"]);
        nessun_gruppo(&["c/Figura (2) 2026-06-01.jpg", "c/Figura (1) 2026-06-01.jpg"]);
        // Con un altro segno sì.
        un_gruppo(&["c/elenco 2026-11-01 (1).pdf", "c/elenco 2026-11-01.pdf"]);
        un_gruppo(&["c/elenco v2 2026-12-01.pdf", "c/elenco v1 2026-11-01.pdf"]);
    }

    #[test]
    fn parole_di_versione_dalla_richiesta() {
        let con = |parole: &[&str], nomi: &[&str]| {
            let parole: Vec<String> = parole.iter().map(|p| p.to_string()).collect();
            super::versioni(&diversi(nomi), &Parole::da(&parole), &mai, &mut 0).len()
        };
        let (tedesco, italiano) = (["c/Plan entwurf.pdf", "c/Plan.pdf"], ["c/Piano bozza.pdf", "c/Piano.pdf"]);
        assert_eq!((con(&["entwurf"], &tedesco), con(&["entwurf"], &italiano)), (1, 0));
        assert_eq!((con(&[], &tedesco), con(&[], &italiano)), (0, 1));
        // Come le scriverebbe una persona. Una vuota non è una parola: quelle di serie restano.
        assert_eq!(con(&["", " Entwurf "], &tedesco), 1);
        assert_eq!(con(&["", " "], &italiano), 1);
        // Gli altri segni non sono parole.
        assert_eq!(con(&["entwurf"], &["c/Plan v2.pdf", "c/Plan (1).pdf"]), 1);
    }

    #[test]
    fn serie_numerate_non_sono_versioni() {
        nessun_gruppo(&["c/Figura (1).jpg", "c/Figura (2).jpg", "c/Figura (200).jpg"]);
        nessun_gruppo(&["c/Screenshot (1).png", "c/Screenshot (1) (2).png"]);
        nessun_gruppo(&["c/tabella (2026).xlsx", "c/tabella (2025).xlsx"]);
        // Basta il file senza numero, o un segno di un altro tipo.
        un_gruppo(&["c/lista (1).pdf", "c/lista.pdf"]);
        un_gruppo(&["c/lista (2).pdf", "c/lista (1).pdf", "c/lista_.pdf"]);
        un_gruppo(&["c/lista (1).pdf", "c/lista v2.pdf"]);
        un_gruppo(&["c/lista (2).pdf", "c/lista v2 (1).pdf"]);
        un_gruppo(&["c/lista (2).pdf", "c/lista (1) v2.pdf"]);
        un_gruppo(&["c/lista (v3).pdf", "c/lista (v2).pdf"]);
        // Limite noto: una serie che ha anche il file senza numero.
        un_gruppo(&["c/Figura (2).jpg", "c/Figura (1).jpg", "c/Figura.jpg"]);
    }

    #[test]
    fn estensioni_diverse_separate() {
        nessun_gruppo(&["c/documento v2.docx", "c/documento.pdf", "c/documento (1)"]);
        un_gruppo(&["c/documento v2.PDF", "c/documento.pdf"]);
    }

    #[test]
    fn senza_estensione_e_col_punto_davanti() {
        un_gruppo(&["c/LEGGIMI (1)", "c/leggimi"]);
        // `.env` è tutto nome; `.env.bak` è un file di tipo `bak`.
        nessun_gruppo(&["c/.env", "c/.env.bak", "c/.env.local"]);
        un_gruppo(&["c/.env (1)", "c/.env"]);
        nessun_gruppo(&["c/.v2", "c/.v3", "c/.def"]);
        // Il segno preso per estensione: non si vede.
        nessun_gruppo(&["c/documento.v2", "c/documento.v3", "c/documento"]);
    }

    #[test]
    fn cartelle_diverse_separate() {
        nessun_gruppo(&["c/documento v2.pdf", "d/documento.pdf", "c/d/documento (1).pdf"]);
    }

    #[test]
    fn serve_almeno_un_segno() {
        // Su un disco che distingue le maiuscole sono due file.
        nessun_gruppo(&["c/Documento.pdf", "c/documento.pdf"]);
        nessun_gruppo(&["c/documento v2.pdf"]);
        nessun_gruppo(&["c/nota_.pdf", "c/nota.pdf"]);
        un_gruppo(&["c/documento v3.pdf", "c/documento v2.pdf"]);
        un_gruppo(&["c/nota_ v2.pdf", "c/nota_.pdf"]);
    }

    #[test]
    fn radice_vuota_ignorata() {
        nessun_gruppo(&["c/(1).pdf", "c/(2).pdf", "c/_v2.pdf"]);
    }

    #[test]
    fn date_da_sole_ignorate() {
        nessun_gruppo(&["c/2026-12-01.pdf", "c/2026-12-02.pdf"]);
        nessun_gruppo(&["c/20261201.pdf", "c/20261202.pdf"]);
    }

    #[test]
    fn piu_recente_per_primo() {
        let mut f = vec![file("c/a.pdf", 10, 1), file("c/a def.pdf", 200, 3), file("c/a v2.pdf", 3000, 2)];
        f[1].nuvola = Nuvola::Si;
        let g = versioni(&f, &mai);
        assert_eq!(percorsi(&g), [["c/a def.pdf", "c/a v2.pdf", "c/a.pdf"]]);
        assert_eq!(g[0].byte_recuperabili, 3010);
        let primo = &g[0].file[0];
        assert_eq!((primo.byte, primo.modificato, primo.nuvola, primo.impronta.as_ref()), (200, 1_700_000_000 + 3 * 3600, Nuvola::Si, None));
    }

    #[test]
    fn byte_recuperabili_senza_traboccare() {
        let f = [file("c/a.pdf", 1, 3), file("c/a v2.pdf", u64::MAX, 2), file("c/a v3.pdf", 5, 1)];
        assert_eq!(versioni(&f, &mai)[0].byte_recuperabili, u64::MAX);
    }

    /// Stesso esito in qualunque ordine arrivino, anche a parità di data.
    #[test]
    fn ordine_ripetibile() {
        let nomi = ["c/b v2.pdf", "c/a.pdf", "c/b.pdf", "c/a v2.pdf", "c/a v2.doc", "c/a.doc", "c/a def.pdf"];
        let attesi: [&[&str]; 3] =
            [&["c/a v2.doc", "c/a.doc"], &["c/a def.pdf", "c/a v2.pdf", "c/a.pdf"], &["c/b v2.pdf", "c/b.pdf"]];
        for gira in 0..nomi.len() {
            let mut f: Vec<_> = nomi.iter().zip(1..).map(|(p, i)| file(p, i, 0)).collect();
            f.rotate_left(gira);
            assert_eq!(percorsi(&versioni(&f, &mai)), attesi);
            f.reverse();
            assert_eq!(percorsi(&versioni(&f, &mai)), attesi);
        }
    }

    /// Le impronte dal nome del file; dice anche per quali file sono state chieste.
    fn con_impronte(f: &[Trovato], nota: impl Fn(&str) -> Option<u8>) -> (usize, Vec<String>) {
        let chieste = RefCell::new(Vec::new());
        let g = versioni(f, &|t| {
            let p = t.percorso.to_str().unwrap();
            chieste.borrow_mut().push(p.to_owned());
            nota(p).map(|n| [n; 32])
        });
        (g.len(), chieste.into_inner())
    }

    #[test]
    fn tutti_identici_sono_doppioni_non_versioni() {
        let f = [file("c/a.pdf", 9, 3), file("c/a (1).pdf", 9, 2), file("c/a (2).pdf", 9, 1), file("c/z.pdf", 9, 1)];
        let (gruppi, chieste) = con_impronte(&f, |_| Some(1));
        assert_eq!(gruppi, 0);
        assert_eq!(chieste, ["c/a.pdf", "c/a (1).pdf", "c/a (2).pdf"], "`z` non è in un gruppo");
    }

    #[test]
    fn identici_solo_in_parte_restano_tutti() {
        let f = [file("c/a.pdf", 9, 3), file("c/a (1).pdf", 9, 2), file("c/a v2.pdf", 9, 1)];
        let nota = |p: &str| Some(u8::from(p.contains("v2")));
        assert_eq!(con_impronte(&f, nota).0, 1);
        let g = versioni(&f, &|t| nota(t.percorso.to_str().unwrap()).map(|n| [n; 32]));
        assert_eq!((g[0].file.len(), g[0].byte_recuperabili), (3, 18), "tutti tranne il più recente");
        // Già le dimensioni dicono che non sono tutti uguali: nessuna impronta.
        un_gruppo(&["c/a.pdf", "c/a (1).pdf"]);
        let misti = [file("c/a.pdf", 9, 3), file("c/a (1).pdf", 9, 2), file("c/a v2.pdf", 8, 1)];
        assert_eq!(versioni(&misti, &mai)[0].file.len(), 3);
    }

    /// Nel dubbio si segnala, e alla prima risposta che basta non se ne chiedono altre.
    #[test]
    fn senza_impronta_non_sono_identici() {
        let f = [file("c/a.pdf", 9, 3), file("c/a (1).pdf", 9, 2), file("c/a (2).pdf", 9, 1)];
        let (gruppi, chieste) = con_impronte(&f, |_| None);
        assert_eq!((gruppi, chieste.len()), (1, 1));
        let (gruppi, chieste) = con_impronte(&f, |p| (!p.contains("(2)")).then_some(1));
        assert_eq!((gruppi, chieste.len()), (1, 3));
        let (gruppi, chieste) = con_impronte(&f, |p| Some(u8::from(p.contains("(1)"))));
        assert_eq!((gruppi, chieste.len()), (1, 2));
    }

    /// Due file vuoti sono uguali senza chiederlo a nessuno.
    #[test]
    fn vuoti_identici_senza_impronta() {
        assert_eq!(versioni(&[file("c/a.pdf", 0, 2), file("c/a (1).pdf", 0, 1)], &mai).len(), 0);
        assert_eq!(versioni(&[file("c/a.pdf", 0, 2), file("c/a (1).pdf", 1, 1)], &mai).len(), 1);
    }
}
