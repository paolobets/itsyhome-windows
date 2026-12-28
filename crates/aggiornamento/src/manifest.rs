//! Il manifest di un rilascio (spec «punti restanti» §5.4). Si legge solo dopo aver verificato la
//! firma sui byte esatti; l'unica porta è `verifica`.
//!
//! Ed25519 in `ring` 0.17: `UnparsedPublicKey::new(&ED25519, 32 byte)`
//! (https://docs.rs/ring/0.17/ring/signature/index.html, letta il 26/12/2026).

use crate::versione::{nome_zip, Versione, FILE, TETTO_FILE, TETTO_MANIFEST, TETTO_TOTALE};
use base64::Engine;
use serde::de::{Deserializer, Error, MapAccess, SeqAccess, Visitor};
use serde::Deserialize;
use std::collections::HashSet;

/// La lunghezza massima delle note, in caratteri.
pub const NOTE_MASSIME: usize = 500;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileManifest {
    pub nome: String,
    pub dimensione: u64,
    pub sha256: [u8; 32],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Manifest {
    pub versione: Versione,
    pub pubblicata: String,
    pub minima: Versione,
    /// Nell'ordine di `FILE`, qualunque sia quello del JSON.
    pub file: [FileManifest; 3],
    pub zip: FileManifest,
    /// Già ripulite: si possono mostrare.
    pub note: String,
}

/// Un manifest con la firma verificata, insieme ai byte e alla firma da cui viene.
#[derive(Clone, Debug)]
pub struct Firmato {
    manifest: Manifest,
    byte: Vec<u8>,
    firma: String,
}

impl Firmato {
    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    pub fn byte(&self) -> &[u8] {
        &self.byte
    }

    /// La firma in base64, senza l'a capo finale.
    pub fn firma(&self) -> &str {
        &self.firma
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErroreManifest {
    TroppoGrande,
    Firma,
    Formato,
    Estraneo,
    File,
    Dimensione,
    Impronta,
}

impl std::fmt::Display for ErroreManifest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            ErroreManifest::TroppoGrande => "manifest troppo grande",
            ErroreManifest::Firma => "firma del manifest non valida",
            ErroreManifest::Formato => "manifest non leggibile",
            ErroreManifest::Estraneo => "manifest di un altro formato, prodotto o piattaforma",
            ErroreManifest::File => "elenco dei file del manifest non valido",
            ErroreManifest::Dimensione => "dimensioni del manifest fuori dai limiti",
            ErroreManifest::Impronta => "impronta del manifest non valida",
        })
    }
}

impl std::error::Error for ErroreManifest {}

/// Perché un manifest autentico non si installa.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NonAmmessa {
    Vecchia,
    TroppoVecchiaLaMia,
    Esclusa,
}

impl std::fmt::Display for NonAmmessa {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            NonAmmessa::Vecchia => "non è più nuova di quella installata",
            NonAmmessa::TroppoVecchiaLaMia => "quella installata è troppo vecchia per saltare a questa",
            NonAmmessa::Esclusa => "versione che non si riprova",
        })
    }
}

/// Verifica la firma sui byte esatti e solo dopo legge il JSON.
pub fn verifica(byte: &[u8], firma_base64: &str, chiavi: &[[u8; 32]]) -> Result<Firmato, ErroreManifest> {
    if byte.len() > TETTO_MANIFEST {
        return Err(ErroreManifest::TroppoGrande);
    }
    // Un a capo finale è ammesso: un file di testo spesso lo ha.
    let firma = firma_base64.strip_suffix('\n').unwrap_or(firma_base64);
    let firma = firma.strip_suffix('\r').unwrap_or(firma);
    let grezza = base64::engine::general_purpose::STANDARD.decode(firma).map_err(|_| ErroreManifest::Firma)?;
    // La lunghezza (64 byte) la controlla `ring`.
    let autentico = chiavi.iter().any(|c| ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, c).verify(byte, &grezza).is_ok());
    if !autentico {
        return Err(ErroreManifest::Firma);
    }
    Ok(Firmato { manifest: leggi(byte)?, byte: byte.to_vec(), firma: firma.to_owned() })
}

/// Il JSON com'è scritto, prima dei controlli. I campi in più si ignorano.
#[derive(Deserialize)]
struct Grezzo {
    formato: u64,
    prodotto: String,
    piattaforma: String,
    versione: String,
    pubblicata: String,
    minima: String,
    file: Vec<FileGrezzo>,
    zip: FileGrezzo,
    note: String,
}

#[derive(Deserialize)]
struct FileGrezzo {
    nome: String,
    dimensione: u64,
    sha256: String,
}

/// Privata: ci si arriva solo da `verifica`, a firma controllata.
fn leggi(byte: &[u8]) -> Result<Manifest, ErroreManifest> {
    serde_json::from_slice::<SenzaRipetizioni>(byte).map_err(|_| ErroreManifest::Formato)?;
    let g: Grezzo = serde_json::from_slice(byte).map_err(|_| ErroreManifest::Formato)?;
    if g.formato != 1 || g.prodotto != "isola" || g.piattaforma != "windows-x86_64" {
        return Err(ErroreManifest::Estraneo);
    }
    let versione = Versione::leggi(&g.versione).ok_or(ErroreManifest::Formato)?;
    let minima = Versione::leggi(&g.minima).ok_or(ErroreManifest::Formato)?;
    if !data(&g.pubblicata) {
        return Err(ErroreManifest::Formato);
    }
    // Tre voci, e ognuno dei tre nomi c'è: quindi nessun doppione e nessun estraneo.
    if g.file.len() != FILE.len() {
        return Err(ErroreManifest::File);
    }
    let trova = |nome: &str| g.file.iter().find(|f| f.nome == nome).ok_or(ErroreManifest::File).and_then(voce);
    let file = [trova(FILE[0])?, trova(FILE[1])?, trova(FILE[2])?];
    // Ogni dimensione è già entro `TETTO_FILE`: la somma non trabocca.
    if file.iter().map(|f| f.dimensione).sum::<u64>() > TETTO_TOTALE {
        return Err(ErroreManifest::Dimensione);
    }
    if g.zip.nome != nome_zip(versione) {
        return Err(ErroreManifest::File);
    }
    Ok(Manifest { versione, pubblicata: g.pubblicata, minima, file, zip: voce(&g.zip)?, note: ripulite(&g.note) })
}

fn voce(f: &FileGrezzo) -> Result<FileManifest, ErroreManifest> {
    if f.dimensione == 0 || f.dimensione > TETTO_FILE {
        return Err(ErroreManifest::Dimensione);
    }
    Ok(FileManifest { nome: f.nome.clone(), dimensione: f.dimensione, sha256: esadecimale(&f.sha256).ok_or(ErroreManifest::Impronta)? })
}

/// 64 cifre esadecimali. Controllate una a una: `from_str_radix` accetterebbe `+1`.
fn esadecimale(s: &str) -> Option<[u8; 32]> {
    if s.len() != 64 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut byte = [0; 32];
    for (n, b) in byte.iter_mut().enumerate() {
        *b = u8::from_str_radix(&s[2 * n..2 * n + 2], 16).ok()?;
    }
    Some(byte)
}

/// La forma `AAAA-MM-GG`: la data di pubblicazione si mostra, non può essere testo libero.
fn data(s: &str) -> bool {
    s.len() == 10 && s.bytes().enumerate().all(|(n, b)| if n == 4 || n == 7 { b == b'-' } else { b.is_ascii_digit() })
}

/// Le note pronte da mostrare: su una riga, senza caratteri invisibili, senza le parole con un
/// collegamento (`://` di qualunque schema, o `www.`), al più `NOTE_MASSIME` caratteri. La pulizia viene prima della ricerca dei
/// collegamenti: un carattere invisibile in mezzo a `http` non deve nasconderlo.
pub fn ripulite(note: &str) -> String {
    let parole: Vec<String> = gestione_protocollo::testo_pulito(note)
        .split(' ')
        .filter(|p| {
            let p = p.to_lowercase();
            !["://", "www."].iter().any(|c| p.contains(c))
        })
        .map(str::to_owned)
        .collect();
    let corte: String = parole.join(" ").chars().take(NOTE_MASSIME).collect();
    corte.trim_end().to_owned()
}

/// Un JSON in cui nessun oggetto, a nessun livello, ripete una chiave. `serde` da solo rifiuta i
/// doppioni dei soli campi che legge.
struct SenzaRipetizioni;

impl<'de> Deserialize<'de> for SenzaRipetizioni {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        d.deserialize_any(SenzaRipetizioni)
    }
}

impl<'de> Visitor<'de> for SenzaRipetizioni {
    type Value = SenzaRipetizioni;

    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("un valore JSON")
    }

    fn visit_bool<E>(self, _: bool) -> Result<Self, E> {
        Ok(self)
    }

    fn visit_i64<E>(self, _: i64) -> Result<Self, E> {
        Ok(self)
    }

    fn visit_u64<E>(self, _: u64) -> Result<Self, E> {
        Ok(self)
    }

    fn visit_f64<E>(self, _: f64) -> Result<Self, E> {
        Ok(self)
    }

    fn visit_str<E>(self, _: &str) -> Result<Self, E> {
        Ok(self)
    }

    fn visit_unit<E>(self) -> Result<Self, E> {
        Ok(self)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut voci: A) -> Result<Self, A::Error> {
        while voci.next_element::<SenzaRipetizioni>()?.is_some() {}
        Ok(self)
    }

    fn visit_map<A: MapAccess<'de>>(self, mut campi: A) -> Result<Self, A::Error> {
        let mut viste = HashSet::new();
        while let Some(chiave) = campi.next_key::<String>()? {
            if !viste.insert(chiave) {
                return Err(A::Error::custom("chiave ripetuta"));
            }
            campi.next_value::<SenzaRipetizioni>()?;
        }
        Ok(self)
    }
}

/// Se da `attuale` si può installare `m`.
pub fn ammessa(m: &Manifest, attuale: Versione, escluse: &[Versione]) -> Result<(), NonAmmessa> {
    if m.versione <= attuale {
        Err(NonAmmessa::Vecchia)
    } else if attuale < m.minima {
        Err(NonAmmessa::TroppoVecchiaLaMia)
    } else if escluse.contains(&m.versione) {
        Err(NonAmmessa::Esclusa)
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::prova::{firma, pubblica, ALTRO_SEME, SEME};
    use crate::versione::{FILE, TETTO_FILE, TETTO_MANIFEST};
    use serde_json::{json, Value};

    fn v(s: &str) -> Versione {
        Versione::leggi(s).unwrap()
    }

    fn voce(nome: &str, dimensione: u64, cifra: &str) -> Value {
        json!({ "nome": nome, "dimensione": dimensione, "sha256": cifra.repeat(32) })
    }

    /// L'esempio della spec, coi nomi di D4 e l'ordine dei file diverso da quello di `FILE`.
    fn buono() -> Value {
        json!({
            "formato": 1, "prodotto": "isola", "piattaforma": "windows-x86_64",
            "versione": "3.1.0", "pubblicata": "2026-12-20", "minima": "3.0.0",
            "file": [
                voce("assistente.exe", 14_203_392, "a1"),
                voce("isola-hook.exe", 1_048_576, "b2"),
                voce("itsyhome-gestione.exe", 812_032, "c3"),
            ],
            "zip": voce("isola-3.1.0-windows-x64.zip", 7_340_032, "d4"),
            "note": "Rispondi a Claude dall'isola. Storico delle attività."
        })
    }

    fn verifica_testo(testo: &[u8]) -> Result<Firmato, ErroreManifest> {
        verifica(testo, &firma(&SEME, testo), &[pubblica(&SEME)])
    }

    /// Il buono con una modifica, rifirmato: l'errore viene dal contenuto, non dalla firma.
    fn con(modifica: impl FnOnce(&mut Value)) -> Result<Firmato, ErroreManifest> {
        let mut m = buono();
        modifica(&mut m);
        verifica_testo(m.to_string().as_bytes())
    }

    fn errore(modifica: impl FnOnce(&mut Value)) -> ErroreManifest {
        con(modifica).expect_err("manifest accettato")
    }

    fn manifest(modifica: impl FnOnce(&mut Value)) -> Manifest {
        con(modifica).expect("manifest rifiutato").manifest().clone()
    }

    #[test]
    fn manifest_buono() {
        let testo = buono().to_string();
        let firmato = verifica_testo(testo.as_bytes()).unwrap();
        assert_eq!(firmato.byte(), testo.as_bytes());
        assert_eq!(firmato.firma(), firma(&SEME, testo.as_bytes()));
        let m = firmato.manifest();
        assert_eq!((m.versione, m.minima, m.pubblicata.as_str()), (v("3.1.0"), v("3.0.0"), "2026-12-20"));
        assert_eq!(m.file.each_ref().map(|f| f.nome.as_str()), FILE);
        assert_eq!(m.file[0], FileManifest { nome: "isola-hook.exe".into(), dimensione: 1_048_576, sha256: [0xb2; 32] });
        assert_eq!(m.file[2].sha256, [0xa1; 32]);
        assert_eq!((m.zip.nome.as_str(), m.zip.dimensione, m.zip.sha256), ("isola-3.1.0-windows-x64.zip", 7_340_032, [0xd4; 32]));
        assert_eq!(m.note, "Rispondi a Claude dall'isola. Storico delle attività.");
    }

    #[test]
    fn firma_estranea_rifiutata() {
        let testo = buono().to_string();
        let estranea = firma(&ALTRO_SEME, testo.as_bytes());
        assert_eq!(verifica(testo.as_bytes(), &estranea, &[pubblica(&SEME)]).unwrap_err(), ErroreManifest::Firma);
    }

    #[test]
    fn json_mai_letto_senza_firma() {
        let spazzatura = b"{ non e' JSON";
        let estranea = firma(&ALTRO_SEME, spazzatura);
        assert_eq!(verifica(spazzatura, &estranea, &[pubblica(&SEME)]).unwrap_err(), ErroreManifest::Firma);
        assert_eq!(verifica_testo(spazzatura).unwrap_err(), ErroreManifest::Formato);
    }

    #[test]
    fn un_byte_in_piu_rompe_la_firma() {
        let testo = buono().to_string();
        let sua = firma(&SEME, testo.as_bytes());
        let allungato = format!("{testo} ");
        assert_eq!(verifica(allungato.as_bytes(), &sua, &[pubblica(&SEME)]).unwrap_err(), ErroreManifest::Firma);
    }

    #[test]
    fn firma_malformata() {
        use base64::engine::general_purpose::STANDARD;
        use base64::Engine;
        let testo = buono().to_string();
        let buona = firma(&SEME, testo.as_bytes());
        let byte = STANDARD.decode(&buona).unwrap();
        let mut lunga = byte.clone();
        lunga.push(0);
        let chiavi = [pubblica(&SEME)];
        let rotte = [String::new(), "non base64!".into(), STANDARD.encode(&byte[..63]), STANDARD.encode(&lunga), format!(" {buona}"), format!("{buona}\n\n")];
        for rotta in rotte {
            assert_eq!(verifica(testo.as_bytes(), &rotta, &chiavi).unwrap_err(), ErroreManifest::Firma, "{rotta:?}");
        }
        for a_capo in ["\n", "\r\n"] {
            let firmato = verifica(testo.as_bytes(), &format!("{buona}{a_capo}"), &chiavi).unwrap();
            assert_eq!(firmato.firma(), buona);
        }
    }

    #[test]
    fn nessuna_chiave_nessun_manifest() {
        let testo = buono().to_string();
        assert_eq!(verifica(testo.as_bytes(), &firma(&SEME, testo.as_bytes()), &[]).unwrap_err(), ErroreManifest::Firma);
    }

    #[test]
    fn due_chiavi() {
        let testo = buono().to_string();
        let chiavi = [pubblica(&SEME), pubblica(&ALTRO_SEME)];
        for seme in [SEME, ALTRO_SEME] {
            assert!(verifica(testo.as_bytes(), &firma(&seme, testo.as_bytes()), &chiavi).is_ok());
        }
    }

    #[test]
    fn formato_prodotto_piattaforma() {
        for (campo, valore) in [("formato", json!(2)), ("prodotto", json!("altro")), ("piattaforma", json!("linux-x86_64"))] {
            assert_eq!(errore(|m| m[campo] = valore), ErroreManifest::Estraneo, "{campo}");
        }
    }

    #[test]
    fn nomi_di_file_estranei() {
        for nome in [r"..\x.exe", r"C:\x.exe", "gestione.exe", "Assistente.exe", "isola-hook.exe"] {
            // Il primo è `assistente.exe`: l'ultimo caso lo fa diventare un secondo `isola-hook.exe`.
            assert_eq!(errore(|m| m["file"][0]["nome"] = json!(nome)), ErroreManifest::File, "{nome}");
        }
        assert_eq!(errore(|m| m["file"].as_array_mut().unwrap().push(voce("x.exe", 1, "00"))), ErroreManifest::File);
        assert_eq!(errore(|m| m["file"].as_array_mut().unwrap().push(voce("assistente.exe", 1, "00"))), ErroreManifest::File);
        assert_eq!(errore(|m| drop(m["file"].as_array_mut().unwrap().pop())), ErroreManifest::File);
        for zip in ["isola-3.2.0-windows-x64.zip", r"..\isola-3.1.0-windows-x64.zip", "assistente.exe"] {
            assert_eq!(errore(|m| m["zip"]["nome"] = json!(zip)), ErroreManifest::File, "{zip}");
        }
    }

    #[test]
    fn dimensioni_oltre_i_tetti() {
        for dimensione in [0, TETTO_FILE + 1, u64::MAX] {
            assert_eq!(errore(|m| m["file"][1]["dimensione"] = json!(dimensione)), ErroreManifest::Dimensione, "{dimensione}");
            assert_eq!(errore(|m| m["zip"]["dimensione"] = json!(dimensione)), ErroreManifest::Dimensione, "zip {dimensione}");
        }
        assert_eq!(manifest(|m| m["file"][1]["dimensione"] = json!(TETTO_FILE)).file[0].dimensione, TETTO_FILE);
        // Ognuno nel suo tetto, insieme oltre i 128 MB.
        let tre = |ultima: u64| move |m: &mut Value| {
            m["file"][0]["dimensione"] = json!(TETTO_FILE);
            m["file"][1]["dimensione"] = json!(TETTO_FILE - 1);
            m["file"][2]["dimensione"] = json!(ultima);
        };
        assert!(con(tre(1)).is_ok());
        assert_eq!(errore(tre(2)), ErroreManifest::Dimensione);
    }

    #[test]
    fn impronta_malformata() {
        let rotte = [String::new(), "a1".repeat(31), "a1".repeat(33), "g1".repeat(32), "+1".repeat(32), "è".repeat(32)];
        for rotta in rotte {
            assert_eq!(errore(|m| m["file"][0]["sha256"] = json!(rotta)), ErroreManifest::Impronta, "{rotta:?}");
            assert_eq!(errore(|m| m["zip"]["sha256"] = json!(rotta)), ErroreManifest::Impronta, "zip {rotta:?}");
        }
        assert_eq!(manifest(|m| m["file"][0]["sha256"] = json!("A1".repeat(32))).file[2].sha256, [0xa1; 32]);
    }

    #[test]
    fn campi_mancanti_o_di_tipo_sbagliato() {
        for campo in ["formato", "prodotto", "piattaforma", "versione", "pubblicata", "minima", "file", "zip", "note"] {
            assert_eq!(errore(|m| drop(m.as_object_mut().unwrap().remove(campo))), ErroreManifest::Formato, "{campo}");
        }
        for (campo, valore) in [("versione", "v3.1.0"), ("versione", "3.1"), ("minima", "3.0"), ("pubblicata", "ieri"), ("pubblicata", "2026-12-20 http://x")] {
            assert_eq!(errore(|m| m[campo] = json!(valore)), ErroreManifest::Formato, "{campo} {valore}");
        }
        assert_eq!(errore(|m| m["file"][0]["dimensione"] = json!("1")), ErroreManifest::Formato);
        assert_eq!(errore(|m| m["file"][0]["dimensione"] = json!(-1)), ErroreManifest::Formato);
    }

    #[test]
    fn campo_ripetuto_rifiutato() {
        let testo = buono().to_string();
        // Un campo noto e uno ignoto, alla radice, in una voce di `file` e in `zip`.
        for (dove, doppio) in [
            (r#""note":"#, r#""note":"x","note":"#),
            (r#""note":"#, r#""extra":1,"extra":2,"note":"#),
            (r#""nome":"assistente.exe""#, r#""nome":"assistente.exe","nome":"assistente.exe""#),
            (r#""nome":"assistente.exe""#, r#""x":1,"x":1,"nome":"assistente.exe""#),
            (r#""nome":"isola-3.1.0"#, r#""dimensione":1,"nome":"isola-3.1.0"#),
            (r#""nome":"isola-3.1.0"#, r#""y":{"z":[{"k":1,"k":2}]},"nome":"isola-3.1.0"#),
        ] {
            let rotto = testo.replacen(dove, doppio, 1);
            assert_ne!(rotto, testo, "{dove}");
            assert_eq!(verifica_testo(rotto.as_bytes()).unwrap_err(), ErroreManifest::Formato, "{doppio}");
        }
    }

    #[test]
    fn manifest_oltre_64_kb() {
        let mut testo = buono().to_string();
        testo.push_str(&" ".repeat(TETTO_MANIFEST - testo.len()));
        assert!(verifica_testo(testo.as_bytes()).is_ok());
        testo.push(' ');
        assert_eq!(verifica_testo(testo.as_bytes()).unwrap_err(), ErroreManifest::TroppoGrande);
        // Il tetto viene prima della firma: oltre misura non si verifica nemmeno.
        let estranea = firma(&ALTRO_SEME, testo.as_bytes());
        assert_eq!(verifica(testo.as_bytes(), &estranea, &[pubblica(&SEME)]).unwrap_err(), ErroreManifest::TroppoGrande);
    }

    fn note(testo: &str) -> String {
        manifest(|m| m["note"] = json!(testo)).note
    }

    #[test]
    fn note_ripulite() {
        assert_eq!(note("uno\u{0007}due\r\ntre\tquattro\u{202E}cinque\u{2066}\u{200F}"), "uno due tre quattrocinque");
        assert_eq!(note("vai su http://cattivo.it/x ora (HTTPS://a.b), o www.esempio.it. Fine"), "vai su ora o Fine");
        assert_eq!(note("apri ht\u{200B}tp://x e WWW\u{00AD}.y ora"), "apri e ora");
        assert_eq!(note(&"è".repeat(600)), "è".repeat(500));
        assert_eq!(note(&format!("{} {}", "a".repeat(499), "b".repeat(10))), "a".repeat(499));
        assert_eq!(note("http://solo.un.collegamento"), "");
        assert_eq!(note("apri ftp://a.b, file:///C:/x MS-Settings://y (steam://run/1) o :// ora: qui"), "apri o ora: qui");
    }

    #[test]
    fn manifest_vecchio_ignorato() {
        let m = manifest(|_| {});
        for attuale in ["3.1.0", "3.1.1", "3.10.0"] {
            assert_eq!(ammessa(&m, v(attuale), &[]), Err(NonAmmessa::Vecchia), "{attuale}");
        }
        assert_eq!(ammessa(&m, v("3.0.9"), &[]), Ok(()));
    }

    #[test]
    fn minima_non_raggiunta() {
        let m = manifest(|m| m["minima"] = json!("3.0.5"));
        assert_eq!(ammessa(&m, v("3.0.4"), &[]), Err(NonAmmessa::TroppoVecchiaLaMia));
        assert_eq!(ammessa(&m, v("3.0.5"), &[]), Ok(()));
    }

    #[test]
    fn versioni_escluse() {
        let m = manifest(|_| {});
        assert_eq!(ammessa(&m, v("3.0.0"), &[v("3.0.9"), v("3.1.0")]), Err(NonAmmessa::Esclusa));
        assert_eq!(ammessa(&m, v("3.0.0"), &[v("3.0.9")]), Ok(()));
    }

    #[test]
    fn campi_in_piu_ammessi() {
        let m = manifest(|m| {
            m["nuovo"] = json!({ "a": [1, 2], "b": null });
            m["file"][0]["altro"] = json!(true);
            m["zip"]["altro"] = json!(1.5);
        });
        assert_eq!(m, manifest(|_| {}));
    }
}
