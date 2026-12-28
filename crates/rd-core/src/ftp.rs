//! A small passive-mode FTP client.

use anyhow::{Result, bail};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;

pub struct Ftp {
    ctrl: BufReader<TcpStream>,
    host: String,
}

impl Ftp {
    pub async fn connect(host: &str, port: u16, user: &str, pass: &str) -> Result<Ftp> {
        let s = TcpStream::connect((host, port)).await?;
        let mut f = Ftp { ctrl: BufReader::new(s), host: host.into() };
        f.expect(220).await?;
        let (code, msg) = f.cmd(&format!("USER {user}")).await?;
        if code == 331 {
            f.ok(&format!("PASS {pass}")).await?;
        } else if code != 230 {
            bail!("FTP login failed: {msg}");
        }
        f.ok("TYPE I").await?;
        Ok(f)
    }

    async fn reply(&mut self) -> Result<(u16, String)> {
        let mut line = String::new();
        if self.ctrl.read_line(&mut line).await? == 0 {
            bail!("FTP connection closed");
        }
        let code: u16 = line.get(..3).and_then(|c| c.parse().ok()).unwrap_or(0);
        let mut all = line.clone();
        if line.as_bytes().get(3) == Some(&b'-') {
            let end = format!("{code:03} ");
            loop {
                line.clear();
                if self.ctrl.read_line(&mut line).await? == 0 {
                    bail!("FTP connection closed");
                }
                all.push_str(&line);
                if line.starts_with(&end) {
                    break;
                }
            }
        }
        Ok((code, all.trim().to_string()))
    }

    async fn expect(&mut self, want: u16) -> Result<String> {
        let (c, m) = self.reply().await?;
        if c != want {
            bail!("FTP: {m}");
        }
        Ok(m)
    }

    async fn cmd(&mut self, c: &str) -> Result<(u16, String)> {
        if c.contains(['\r', '\n']) {
            bail!("Invalid FTP path");
        }
        self.ctrl.get_mut().write_all(format!("{c}\r\n").as_bytes()).await?;
        self.reply().await
    }

    async fn ok(&mut self, c: &str) -> Result<String> {
        let (code, m) = self.cmd(c).await?;
        if !(200..400).contains(&code) {
            bail!("FTP: {m}");
        }
        Ok(m)
    }

    pub async fn size(&mut self, path: &str) -> Option<u64> {
        let (c, m) = self.cmd(&format!("SIZE {path}")).await.ok()?;
        (c == 213).then(|| m[4..].trim().parse().ok()).flatten()
    }

    pub async fn retrieve(&mut self, path: &str, from: u64) -> Result<TcpStream> {
        let port = match self.cmd("EPSV").await? {
            (229, m) => m.split('|').nth(3).and_then(|p| p.parse::<u16>().ok()),
            _ => None,
        };
        let port = match port {
            Some(p) => p,
            None => {
                let m = self.ok("PASV").await?;
                let inner = m.split('(').nth(1).and_then(|x| x.split(')').next()).unwrap_or("");
                let n: Vec<u16> = inner.split(',').filter_map(|x| x.trim().parse().ok()).collect();
                if n.len() != 6 {
                    bail!("FTP: bad passive reply");
                }
                n[4] * 256 + n[5]
            }
        };
        let data = TcpStream::connect((self.host.as_str(), port)).await?;
        if from > 0 {
            self.ok(&format!("REST {from}")).await?;
        }
        let (c, m) = self.cmd(&format!("RETR {path}")).await?;
        if c != 150 && c != 125 {
            bail!("FTP: {m}");
        }
        Ok(data)
    }

    pub async fn quit(mut self) {
        let _ = self.cmd("QUIT").await;
    }
}
