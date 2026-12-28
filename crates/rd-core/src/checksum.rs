use sha2::Digest;
use std::io::Read;
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Algo {
    Crc32,
    Md5,
    Sha1,
    Sha256,
    Sha512,
}

impl Algo {
    pub const ALL: [Algo; 5] = [Algo::Crc32, Algo::Md5, Algo::Sha1, Algo::Sha256, Algo::Sha512];
    pub fn label(self) -> &'static str {
        match self {
            Algo::Crc32 => "CRC32",
            Algo::Md5 => "MD5",
            Algo::Sha1 => "SHA-1",
            Algo::Sha256 => "SHA-256",
            Algo::Sha512 => "SHA-512",
        }
    }
}

/// Accepts `sha256:abcd…` or a bare hex digest whose length names the algorithm.
pub fn parse(expected: &str) -> Option<(Algo, String)> {
    let e = expected.trim().to_ascii_lowercase();
    let hex = e.rsplit([':', '=']).next()?.trim().to_string();
    if hex.is_empty() || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let algo = match hex.len() {
        8 => Algo::Crc32,
        32 => Algo::Md5,
        40 => Algo::Sha1,
        64 => Algo::Sha256,
        128 => Algo::Sha512,
        _ => return None,
    };
    Some((algo, hex))
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn run<D: Digest>(mut f: std::fs::File, mut d: D) -> std::io::Result<String> {
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        d.update(&buf[..n]);
    }
    Ok(hex(&d.finalize()))
}

pub fn compute(path: &Path, algo: Algo) -> std::io::Result<String> {
    let mut f = std::fs::File::open(path)?;
    match algo {
        Algo::Crc32 => {
            let mut h = crc32fast::Hasher::new();
            let mut buf = vec![0u8; 1 << 20];
            loop {
                let n = f.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                h.update(&buf[..n]);
            }
            Ok(format!("{:08x}", h.finalize()))
        }
        Algo::Md5 => run(f, md5::Md5::new()),
        Algo::Sha1 => run(f, sha1::Sha1::new()),
        Algo::Sha256 => run(f, sha2::Sha256::new()),
        Algo::Sha512 => run(f, sha2::Sha512::new()),
    }
}
