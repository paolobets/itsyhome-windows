//! Lo SHA-256 di un file, letto a pezzi.

use std::io::Read;
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErroreFile {
    Lettura,
    Dimensione,
}

impl std::fmt::Display for ErroreFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            ErroreFile::Lettura => "file non leggibile",
            ErroreFile::Dimensione => "dimensione del file diversa da quella attesa",
        })
    }
}

impl std::error::Error for ErroreFile {}

/// L'impronta di un file di `dimensione` byte esatti. Oltre quella misura la lettura si ferma.
pub fn impronta_file(p: &Path, dimensione: u64) -> Result<[u8; 32], ErroreFile> {
    impronta(std::fs::File::open(p).map_err(|_| ErroreFile::Lettura)?, dimensione)
}

fn impronta(mut lettore: impl Read, dimensione: u64) -> Result<[u8; 32], ErroreFile> {
    let mut conto = ring::digest::Context::new(&ring::digest::SHA256);
    let mut pezzo = vec![0; 64 * 1024];
    let mut letti = 0u64;
    loop {
        let n = match lettore.read(&mut pezzo) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return Err(ErroreFile::Lettura),
        };
        letti += n as u64;
        if letti > dimensione {
            return Err(ErroreFile::Dimensione);
        }
        conto.update(&pezzo[..n]);
    }
    if letti != dimensione {
        return Err(ErroreFile::Dimensione);
    }
    conto.finish().as_ref().try_into().map_err(|_| ErroreFile::Lettura)
}

#[cfg(test)]
mod test {
    use super::*;

    /// SHA-256 di «abc» (FIPS 180-2, appendice B.1).
    const ABC: [u8; 32] = [
        0xba, 0x78, 0x16, 0xbf, 0x8f, 0x01, 0xcf, 0xea, 0x41, 0x41, 0x40, 0xde, 0x5d, 0xae, 0x22, 0x23, 0xb0, 0x03, 0x61, 0xa3, 0x96, 0x17, 0x7a, 0x9c, 0xb4, 0x10, 0xff, 0x61, 0xf2, 0x00,
        0x15, 0xad,
    ];

    #[test]
    fn impronta_solo_alla_dimensione_esatta() {
        let cartella = tempfile::tempdir().unwrap();
        let file = cartella.path().join("a.bin");
        std::fs::write(&file, b"abc").unwrap();
        assert_eq!(impronta_file(&file, 3), Ok(ABC));
        assert_eq!(impronta_file(&file, 2), Err(ErroreFile::Dimensione));
        assert_eq!(impronta_file(&file, 4), Err(ErroreFile::Dimensione));
        assert_eq!(impronta_file(&cartella.path().join("manca.bin"), 3), Err(ErroreFile::Lettura));
    }

    /// Dà i suoi byte in una lettura sola; ogni lettura dopo è un errore.
    struct UnaVolta(&'static [u8]);

    impl Read for UnaVolta {
        fn read(&mut self, dove: &mut [u8]) -> std::io::Result<usize> {
            if self.0.is_empty() {
                return Err(std::io::Error::other("letto ancora"));
            }
            std::mem::take(&mut self.0).read(dove)
        }
    }

    /// Superata la dimensione non si legge più: un file smisurato non si scorre fino in fondo.
    #[test]
    fn oltre_la_dimensione_non_legge_piu() {
        assert_eq!(impronta(UnaVolta(b"abcd"), 3), Err(ErroreFile::Dimensione));
        // Il lettore di prova l'errore lo sa dare: entro la dimensione si legge ancora, e si vede.
        assert_eq!(impronta(UnaVolta(b"abc"), 3), Err(ErroreFile::Lettura));
    }

    /// Più di un giro di lettura: il conto e l'impronta valgono su tutto il file.
    #[test]
    fn impronta_di_un_file_grande() {
        let cartella = tempfile::tempdir().unwrap();
        let file = cartella.path().join("g.bin");
        let dati: Vec<u8> = (0..200_000u32).map(|n| n as u8).collect();
        std::fs::write(&file, &dati).unwrap();
        let attesa = ring::digest::digest(&ring::digest::SHA256, &dati);
        assert_eq!(impronta_file(&file, 200_000).unwrap().as_slice(), attesa.as_ref());
        assert_eq!(impronta_file(&file, 100_000), Err(ErroreFile::Dimensione));
    }
}
