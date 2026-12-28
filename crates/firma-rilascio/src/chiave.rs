//! La chiave privata Ed25519 dei rilasci e il suo file cifrato (spec «punti restanti» §5.6).
//!
//! **Il file** è un JSON: `formato`, `kdf` coi suoi parametri, `sale`, `nonce`, la chiave pubblica e il
//! seme cifrato con XChaCha20-Poly1305. La chiave che cifra viene dalla frase segreta con scrypt,
//! N = 2^17, r = 8, p = 1
//! (https://cheatsheetseries.owasp.org/cheatsheets/Password_Storage_Cheat_Sheet.html, letta il
//! 26/12/2026). Tutto ciò che non è cifrato è autenticato come dati associati. I parametri si
//! scrivono ma non si scelgono dal file: altri valori sono un altro formato.
//!
//! **Che cosa si può distinguere.** Se la decifrazione non riesce, la frase è sbagliata oppure sale,
//! nonce, chiave pubblica o seme cifrato sono stati cambiati: Poly1305 dice solo «no», e i due casi
//! sono lo stesso errore, `FraseSbagliata`. `Formato` è ciò che si vede senza la frase.
//!
//! **In memoria** il seme, la chiave derivata e la coppia di `ring` si azzerano quando cadono. Non si
//! azzera quello che le librerie tengono per sé mentre lavorano: i 128 MB di `scrypt`, gli stati di
//! SHA-2 e HMAC, le copie sullo stack di `ring`. Finiscono col processo, che dura pochi secondi.

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use chacha20poly1305::aead::{AeadInPlace, KeyInit};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use ring::rand::{SecureRandom, SystemRandom};
use ring::signature::{Ed25519KeyPair, KeyPair};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

const FORMATO: u32 = 1;
const KDF: &str = "scrypt";
const SALE: usize = 16;
const NONCE: usize = 24;
/// Il seme cifrato con in coda l'etichetta di Poly1305.
const CIFRATO: usize = 32 + 16;

/// La lunghezza minima della frase segreta, in caratteri (spec §5.6).
const FRASE_MINIMA: usize = 16;

/// Il costo di scrypt: `n` è il logaritmo in base 2 di N.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Parametri {
    n: u8,
    r: u32,
    p: u32,
}

impl Parametri {
    pub const VERI: Parametri = Parametri { n: 17, r: 8, p: 1 };

    /// Per le prove: ogni decifrazione coi parametri veri dura decimi di secondo.
    #[cfg(test)]
    pub const fn di_prova() -> Parametri {
        Parametri { n: 4, ..Parametri::VERI }
    }
}

/// Un segreto di 32 byte che sta fermo nello heap: spostare il valore non ne lascia copie.
type Segreto = Box<Zeroizing<[u8; 32]>>;

/// La chiave privata dei rilasci. Senza `Clone`, e `Debug` non mostra il seme.
pub struct ChiavePrivata {
    seme: Segreto,
    pubblica: [u8; 32],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErroreChiave {
    /// Non è un file di chiave, o ha altri parametri.
    Formato,
    /// La frase è sbagliata, o il file è stato cambiato: non si distingue.
    FraseSbagliata,
}

impl std::fmt::Display for ErroreChiave {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            ErroreChiave::Formato => "Non è un file di chiave di isola-firma, o è rovinato.",
            ErroreChiave::FraseSbagliata => "La frase segreta è sbagliata, oppure il file della chiave è stato cambiato.",
        })
    }
}

impl std::error::Error for ErroreChiave {}

impl std::fmt::Debug for ChiavePrivata {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ChiavePrivata").field("pubblica", &STANDARD.encode(self.pubblica)).finish_non_exhaustive()
    }
}

/// La coppia di `ring`, che da sé non si azzera.
struct Coppia(Ed25519KeyPair);

// Due numeri di 32 byte e la chiave pubblica, senza puntatori: se un aggiornamento di `ring` cambia
// questa forma non si compila, e `Drop` qui sotto va rivisto.
const _: () = assert!(std::mem::size_of::<Ed25519KeyPair>() == 96 && !std::mem::needs_drop::<Ed25519KeyPair>());

impl Drop for Coppia {
    fn drop(&mut self) {
        // SAFETY: `Ed25519KeyPair` è fatta di soli byte, senza riferimenti e senza `Drop` (vedi sopra), e
        // dopo questo nessuno la usa più.
        unsafe { zeroize::zeroize_flat_type(&mut self.0) }
    }
}

impl Coppia {
    fn di(seme: &Segreto) -> Coppia {
        Coppia(Ed25519KeyPair::from_seed_unchecked(&seme[..]).expect("un seme è di 32 byte"))
    }
}

impl ChiavePrivata {
    pub fn genera() -> Result<Self, String> {
        let mut seme = Segreto::default();
        a_caso(&mut seme[..])?;
        Ok(ChiavePrivata::da_seme(seme))
    }

    fn da_seme(seme: Segreto) -> Self {
        let mut pubblica = [0; 32];
        pubblica.copy_from_slice(Coppia::di(&seme).0.public_key().as_ref());
        ChiavePrivata { seme, pubblica }
    }

    pub fn pubblica(&self) -> [u8; 32] {
        self.pubblica
    }

    /// La firma dei byte esatti, in base64 e con l'a capo finale.
    pub fn firma(&self, byte: &[u8]) -> String {
        format!("{}\n", STANDARD.encode(Coppia::di(&self.seme).0.sign(byte)))
    }
}

/// Byte casuali dal sistema.
pub fn a_caso(dove: &mut [u8]) -> Result<(), String> {
    SystemRandom::new().fill(dove).map_err(|_| "Il sistema non dà numeri casuali.".to_owned())
}

const FRASE_ACCENTI: &str = "Nella frase segreta usa solo lettere senza accenti, cifre, spazi e segni come ! ? , . - : una lettera accentata può arrivare in un'altra forma da un'altra tastiera o da un testo incollato, e la chiave non si aprirebbe più.";

/// Se la frase va bene per una chiave nuova. Chi apre un file che c'è già non passa da qui.
pub fn frase_ammessa(frase: &str) -> Result<(), String> {
    if frase.chars().count() < FRASE_MINIMA {
        return Err(format!("La frase segreta deve avere almeno {FRASE_MINIMA} caratteri."));
    }
    if !frase.bytes().all(|b| matches!(b, b' '..=b'~')) {
        return Err(FRASE_ACCENTI.to_owned());
    }
    Ok(())
}

/// Il file com'è scritto.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Busta {
    formato: u32,
    kdf: String,
    n: u8,
    r: u32,
    p: u32,
    sale: String,
    nonce: String,
    pubblica: String,
    cifrato: String,
}

/// Le parti in chiaro del file, che la cifratura autentica.
struct Intestazione {
    costo: Parametri,
    sale: [u8; SALE],
    nonce: [u8; NONCE],
    pubblica: [u8; 32],
}

impl Intestazione {
    /// I dati associati: ogni campo ha una lunghezza fissa, quindi due intestazioni diverse non danno mai
    /// gli stessi byte.
    fn associati(&self) -> Vec<u8> {
        let Parametri { n, r, p } = self.costo;
        let numeri = [FORMATO, u32::from(n), r, p].map(u32::to_le_bytes).concat();
        [b"isola-firma/chiave/scrypt/xchacha20poly1305".as_slice(), &numeri, &self.sale, &self.nonce, &self.pubblica].concat()
    }

    /// La cifratura con la chiave che viene dalla frase.
    fn cifratura(&self, frase: &str) -> XChaCha20Poly1305 {
        let mut chiave = Segreto::default();
        let Parametri { n, r, p } = self.costo;
        let costo = scrypt::Params::new(n, r, p, chiave.len()).expect("parametri fissi e validi");
        scrypt::scrypt(frase.as_bytes(), &self.sale, &costo, &mut chiave[..]).expect("32 byte");
        XChaCha20Poly1305::new(chiave[..].into())
    }
}

/// Il file della chiave, cifrato con la frase. `costo` è `Parametri::VERI`, tranne nelle prove.
pub fn cifra(k: &ChiavePrivata, frase: &str, costo: Parametri) -> Result<Vec<u8>, String> {
    frase_ammessa(frase)?;
    chiudi(k, frase, costo)
}

/// `cifra` senza il controllo della frase.
fn chiudi(k: &ChiavePrivata, frase: &str, costo: Parametri) -> Result<Vec<u8>, String> {
    let mut testa = Intestazione { costo, sale: [0; SALE], nonce: [0; NONCE], pubblica: k.pubblica };
    a_caso(&mut testa.sale)?;
    a_caso(&mut testa.nonce)?;
    // Si cifra sul posto: il seme non passa da nessun altro vettore.
    let mut seme = Segreto::default();
    seme.copy_from_slice(&k.seme[..]);
    let etichetta = testa
        .cifratura(frase)
        .encrypt_in_place_detached(XNonce::from_slice(&testa.nonce), &testa.associati(), &mut seme[..])
        .map_err(|_| "Non riesco a cifrare la chiave.".to_owned())?;
    let busta = Busta {
        formato: FORMATO,
        kdf: KDF.to_owned(),
        n: costo.n,
        r: costo.r,
        p: costo.p,
        sale: STANDARD.encode(testa.sale),
        nonce: STANDARD.encode(testa.nonce),
        pubblica: STANDARD.encode(testa.pubblica),
        cifrato: STANDARD.encode([&seme[..], &etichetta[..]].concat()),
    };
    serde_json::to_vec(&busta).map_err(|_| "Non riesco a scrivere il file della chiave.".to_owned())
}

/// La chiave pubblica scritta nel file. Senza la frase non è autenticata: serve a fermarsi prima di una
/// compilazione lunga, e dopo decide `decifra`.
pub fn pubblica_dichiarata(file: &[u8]) -> Result<[u8; 32], ErroreChiave> {
    let b: Busta = serde_json::from_slice(file).map_err(|_| ErroreChiave::Formato)?;
    esatti(&b.pubblica)
}

/// La chiave del file. `costo` è `Parametri::VERI`, tranne nelle prove: un file con altri parametri è
/// `Formato`, e non si prova nemmeno a derivare la chiave.
pub fn decifra(file: &[u8], frase: &str, costo: Parametri) -> Result<ChiavePrivata, ErroreChiave> {
    let b: Busta = serde_json::from_slice(file).map_err(|_| ErroreChiave::Formato)?;
    if b.formato != FORMATO || b.kdf != KDF || (Parametri { n: b.n, r: b.r, p: b.p }) != costo {
        return Err(ErroreChiave::Formato);
    }
    let testa = Intestazione { costo, sale: esatti(&b.sale)?, nonce: esatti(&b.nonce)?, pubblica: esatti(&b.pubblica)? };
    let cifrato: [u8; CIFRATO] = esatti(&b.cifrato)?;
    let (cifrato, etichetta) = cifrato.split_at(32);
    let mut seme = Segreto::default();
    seme.copy_from_slice(cifrato);
    testa
        .cifratura(frase)
        .decrypt_in_place_detached(XNonce::from_slice(&testa.nonce), &testa.associati(), &mut seme[..], etichetta.into())
        .map_err(|_| ErroreChiave::FraseSbagliata)?;
    let k = ChiavePrivata::da_seme(seme);
    if k.pubblica != testa.pubblica {
        return Err(ErroreChiave::Formato);
    }
    Ok(k)
}

/// Un campo in base64 di `N` byte esatti.
fn esatti<const N: usize>(testo: &str) -> Result<[u8; N], ErroreChiave> {
    let byte = STANDARD.decode(testo).map_err(|_| ErroreChiave::Formato)?;
    byte.try_into().map_err(|_| ErroreChiave::Formato)
}

#[cfg(test)]
pub(crate) mod test {
    use super::*;
    use serde_json::{json, Value};

    pub const FRASE: &str = "quattro cavalli blu al mare";
    const PROVA: Parametri = Parametri::di_prova();

    /// Una chiave e il suo file, col costo di prova.
    fn chiave_e_file() -> (ChiavePrivata, Vec<u8>) {
        let k = ChiavePrivata::genera().unwrap();
        let file = cifra(&k, FRASE, PROVA).unwrap();
        (k, file)
    }

    fn esito(file: &[u8], frase: &str) -> Result<[u8; 32], ErroreChiave> {
        decifra(file, frase, PROVA).map(|k| k.pubblica())
    }

    /// Il segreto come potrebbe comparire in un testo o in un file.
    fn forme(byte: &[u8]) -> Vec<Vec<u8>> {
        let hex: String = byte.iter().map(|b| format!("{b:02x}")).collect();
        let base = [STANDARD.encode(byte), base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(byte)];
        let testi = [hex.to_uppercase(), hex, format!("{byte:?}")].into_iter().chain(base);
        // Base64 senza la coda, che cambia se il segreto è seguito da altro.
        testi.map(|t| t.trim_end_matches('=').as_bytes()[..40].to_vec()).chain([byte.to_vec()]).collect()
    }

    pub fn contiene(dove: &[u8], che_cosa: &[u8]) -> bool {
        dove.windows(che_cosa.len()).any(|w| w == che_cosa)
    }

    #[test]
    fn andata_e_ritorno() {
        let (k, file) = chiave_e_file();
        let riletta = decifra(&file, FRASE, PROVA).unwrap();
        assert_eq!(riletta.pubblica(), k.pubblica());
        assert_eq!(riletta.firma(b"prova"), k.firma(b"prova"));
        // Sale e nonce nuovi ogni volta: la stessa chiave con la stessa frase dà un altro file.
        let campo = |file: &[u8], nome: &str| serde_json::from_slice::<Value>(file).unwrap()[nome].clone();
        let altro = cifra(&k, FRASE, PROVA).unwrap();
        for nome in ["sale", "nonce", "cifrato"] {
            assert_ne!(campo(&file, nome), campo(&altro, nome), "{nome}");
        }
        assert_ne!(ChiavePrivata::genera().unwrap().pubblica(), k.pubblica());
    }

    /// La sola prova col costo vero: i parametri sono quelli della spec, e il file si riapre.
    #[test]
    fn coi_parametri_veri() {
        let k = ChiavePrivata::genera().unwrap();
        let file = cifra(&k, FRASE, Parametri::VERI).unwrap();
        let v: Value = serde_json::from_slice(&file).unwrap();
        assert_eq!((&v["formato"], &v["kdf"], &v["n"], &v["r"], &v["p"]), (&json!(1), &json!("scrypt"), &json!(17), &json!(8), &json!(1)));
        let lungo = |nome: &str| STANDARD.decode(v[nome].as_str().unwrap()).unwrap().len();
        assert_eq!((lungo("sale"), lungo("nonce"), lungo("pubblica"), lungo("cifrato")), (16, 24, 32, 48));
        assert_eq!(v.as_object().unwrap().len(), 9);
        assert_eq!(decifra(&file, FRASE, Parametri::VERI).unwrap().pubblica(), k.pubblica());
    }

    #[test]
    fn frase_sbagliata() {
        let (_, file) = chiave_e_file();
        for no in ["", "Quattro cavalli blu al mare", "quattro cavalli blu al mare ", "tutta un'altra frase"] {
            assert_eq!(esito(&file, no), Err(ErroreChiave::FraseSbagliata), "{no:?}");
        }
        assert!(esito(&file, FRASE).is_ok());
    }

    #[test]
    fn file_senza_chiave_in_chiaro() {
        let (k, file) = chiave_e_file();
        for forma in forme(&k.seme[..]) {
            assert!(!contiene(&file, &forma));
        }
        assert!(!contiene(&file, FRASE.as_bytes()));
        // La stessa ricerca trova la chiave pubblica, che in chiaro c'è.
        assert!(forme(&k.pubblica()).iter().any(|forma| contiene(&file, forma)));
    }

    /// Il file non sceglie quanto costa provare una frase, né la memoria da occupare.
    #[test]
    fn parametri_diversi_rifiutati() {
        let (_, file) = chiave_e_file();
        let buono: Value = serde_json::from_slice(&file).unwrap();
        // `serde_json` qui può tenere l'ordine di inserimento: il contrario si scrive a mano.
        let al_contrario: Vec<String> = buono.as_object().unwrap().iter().rev().map(|(nome, valore)| format!("\"{nome}\":{valore}")).collect();
        let al_contrario = format!("{{{}}}", al_contrario.join(","));
        assert_ne!(al_contrario.as_bytes(), file);
        assert!(esito(al_contrario.as_bytes(), FRASE).is_ok(), "l'ordine dei campi non conta");
        for (nome, valore) in [
            ("formato", json!(2)), ("formato", json!(0)), ("kdf", json!("argon2id")), ("kdf", json!("SCRYPT")),
            ("n", json!(3)), ("n", json!(5)), ("n", json!(17)), ("n", json!(63)), ("n", json!("4")), ("r", json!(1)), ("r", json!(4_294_967_295u32)),
            ("p", json!(2)), ("p", json!(0)), ("sale", json!("")), ("nonce", json!("AAAA")), ("pubblica", json!("AAAA")), ("cifrato", json!(STANDARD.encode([0; 49]))),
            ("altro", json!(1)),
        ] {
            let mut v = buono.clone();
            v[nome] = valore;
            assert_eq!(esito(&serde_json::to_vec(&v).unwrap(), FRASE), Err(ErroreChiave::Formato), "{nome} {}", v[nome]);
        }
        for nome in buono.as_object().unwrap().keys() {
            let mut v = buono.clone();
            v.as_object_mut().unwrap().remove(nome);
            assert_eq!(esito(&serde_json::to_vec(&v).unwrap(), FRASE), Err(ErroreChiave::Formato), "senza {nome}");
        }
        // Un file di prova non vale per lo strumento vero.
        assert_eq!(decifra(&file, FRASE, Parametri::VERI).map(|k| k.pubblica()), Err(ErroreChiave::Formato));
    }

    /// Ogni byte, con ogni altro valore, e ogni taglio.
    #[test]
    fn file_troncato_o_cambiato() {
        let (k, file) = chiave_e_file();
        assert_eq!(esito(&file, FRASE), Ok(k.pubblica()));
        for lungo in 0..file.len() {
            assert!(esito(&file[..lungo], FRASE).is_err(), "tagliato a {lungo}");
        }
        let mut cambiato = file.clone();
        for i in 0..file.len() {
            for bit in 1..=255u8 {
                cambiato[i] = file[i] ^ bit;
                assert!(esito(&cambiato, FRASE).is_err(), "byte {i} xor {bit}");
            }
            cambiato[i] = file[i];
        }
    }

    /// Le parti in chiaro sono autenticate: cambiate con altre valide, la decifrazione non riesce.
    #[test]
    fn intestazione_autenticata() {
        let (_, file) = chiave_e_file();
        let (_, altro) = chiave_e_file();
        let (buono, altro): (Value, Value) = (serde_json::from_slice(&file).unwrap(), serde_json::from_slice(&altro).unwrap());
        for nome in ["sale", "nonce", "pubblica", "cifrato"] {
            let mut v = buono.clone();
            v[nome] = altro[nome].clone();
            assert_eq!(esito(&serde_json::to_vec(&v).unwrap(), FRASE), Err(ErroreChiave::FraseSbagliata), "{nome}");
        }
    }

    /// Anche a file autentico: una chiave pubblica che non è quella del seme non passa.
    #[test]
    fn pubblica_di_un_altro_seme() {
        let (mut k, _) = chiave_e_file();
        k.pubblica = ChiavePrivata::genera().unwrap().pubblica();
        let file = cifra(&k, FRASE, PROVA).unwrap();
        assert_eq!(esito(&file, FRASE), Err(ErroreChiave::Formato));
    }

    #[test]
    fn frase_corta() {
        let k = ChiavePrivata::genera().unwrap();
        for (frase, ammessa) in [("quindici caratt", false), ("sedici caratteri", true), (" ~!\"$%&/()=?^|\\@#", true)] {
            assert_eq!(frase_ammessa(frase).is_ok(), ammessa, "{frase}");
            assert_eq!(cifra(&k, frase, PROVA).is_ok(), ammessa, "{frase}");
        }
    }

    /// Una chiave nuova non nasce con una frase che un'altra tastiera potrebbe scrivere in un altro modo;
    /// un file che ce l'ha si apre lo stesso.
    #[test]
    fn frase_senza_accenti_solo_per_una_chiave_nuova() {
        let k = ChiavePrivata::genera().unwrap();
        for frase in ["quattro cavalli blu, perché no", "quattro cavalli blu, perche\u{301} no", "quattro\u{a0}cavalli blu al mare", "quattro cavalli blu\tal mare", "quattro cavalli blu 🐎🐎"] {
            let errore = frase_ammessa(frase).unwrap_err();
            assert!(errore.contains("accenti") && !errore.contains("cavalli"), "{errore}");
            assert!(cifra(&k, frase, PROVA).is_err(), "{frase}");
            let file = chiudi(&k, frase, PROVA).unwrap();
            assert_eq!(esito(&file, frase), Ok(k.pubblica()), "{frase}");
        }
    }

    /// Il seme del vettore 1 di RFC 8032 §7.1: la chiave pubblica e la firma sono quelle dello standard.
    #[test]
    fn vettore_di_rfc_8032() {
        let hex = |s: &str| -> Vec<u8> { (0..s.len() / 2).map(|n| u8::from_str_radix(&s[2 * n..2 * n + 2], 16).unwrap()).collect() };
        let mut seme = Segreto::default();
        seme.copy_from_slice(&hex("9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60"));
        let k = ChiavePrivata::da_seme(seme);
        assert_eq!(k.pubblica().to_vec(), hex("d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a"));
        let firma = "e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e065224901555fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b";
        assert_eq!(k.firma(b""), format!("{}\n", STANDARD.encode(hex(firma))));
    }

    /// Quello che firma lo strumento lo accetta il codice di isola, e solo con la chiave giusta.
    #[test]
    fn firmato_dallo_strumento_accettato_da_isola() {
        let (k, file) = chiave_e_file();
        let riletta = decifra(&file, FRASE, PROVA).unwrap();
        let r = aggiornamento::prova::Rilascio::nuovo("3.1.0");
        let firma = riletta.firma(&r.manifest);
        let firmato = aggiornamento::verifica(&r.manifest, &firma, &[k.pubblica()]).unwrap();
        assert_eq!(firmato.manifest().versione, r.versione);
        let altra = ChiavePrivata::genera().unwrap().pubblica();
        assert!(aggiornamento::verifica(&r.manifest, &firma, &[altra]).is_err());
        assert!(aggiornamento::verifica(&r.manifest, &firma, &[altra, k.pubblica()]).is_ok(), "durante una rotazione");
        let mut altro = r.manifest.clone();
        altro[20] ^= 1;
        assert!(aggiornamento::verifica(&altro, &firma, &[k.pubblica()]).is_err());
    }

    #[test]
    fn debug_senza_segreti() {
        let (k, file) = chiave_e_file();
        let testi = [
            format!("{k:?} {k:#?}"),
            format!("{:?}", decifra(&file, FRASE, PROVA)),
            format!("{0:?} {0}", decifra(&file, "la frase di un altro", PROVA).unwrap_err()),
            format!("{0:?} {0}", decifra(b"{", FRASE, PROVA).unwrap_err()),
            cifra(&k, "frase corta", PROVA).unwrap_err(),
        ];
        for testo in &testi {
            for forma in forme(&k.seme[..]) {
                assert!(!contiene(testo.as_bytes(), &forma), "{testo}");
            }
            for frase in [FRASE, "la frase di un altro", "frase corta"] {
                assert!(!testo.contains(frase), "{testo}");
            }
        }
        assert!(testi[0].contains(&STANDARD.encode(k.pubblica())), "la pubblica si può dire: {}", testi[0]);
    }
}
