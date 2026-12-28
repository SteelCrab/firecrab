use super::{Failure, Plan, release};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::Path;
use std::time::Duration;

pub fn sums(base: &str) -> Result<String, Failure> {
    String::from_utf8(
        release::get(&format!("{base}/SHA256SUMS"), 1_000_000).map_err(|_| "network")?,
    )
    .map_err(|_| "invalid")
}

pub fn space(available: u64, size: u64) -> Result<(), Failure> {
    if available < size.saturating_mul(3).saturating_add(16_000_000) {
        return Err("space");
    }
    Ok(())
}

pub fn matches(path: &Path, size: u64, digest: &str) -> bool {
    if !path
        .symlink_metadata()
        .is_ok_and(|m| m.is_file() && m.len() == size)
    {
        return false;
    }
    let Ok(mut file) = File::open(path) else {
        return false;
    };
    let mut hash = Sha256::new();
    let mut buffer = [0; 65536];
    loop {
        match file.read(&mut buffer) {
            Ok(0) => return hex::encode(hash.finalize()) == digest,
            Ok(n) => hash.update(&buffer[..n]),
            Err(_) => return false,
        }
    }
}

pub fn download(
    url: &str,
    path: &Path,
    size: u64,
    digest: &str,
    progress: &mut dyn FnMut(u64) -> Result<(), Failure>,
) -> Result<(), Failure> {
    if matches(path, size, digest) {
        return progress(size);
    }
    let mut response = reqwest::blocking::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(600))
        .user_agent("firecrab")
        .build()
        .and_then(|client| client.get(url).send())
        .and_then(reqwest::blocking::Response::error_for_status)
        .map_err(|_| "network")?;
    let mut file =
        tempfile::NamedTempFile::new_in(path.parent().ok_or("folder")?).map_err(|_| "folder")?;
    let mut buffer = [0; 65536];
    let mut read = 0;
    loop {
        let n = response.read(&mut buffer).map_err(|_| "network")?;
        if n == 0 {
            break;
        }
        read += n as u64;
        if read > size {
            return Err("invalid");
        }
        file.write_all(&buffer[..n]).map_err(|_| "space")?;
        progress(read)?;
    }
    if read != size {
        return Err("network");
    }
    file.as_file().sync_all().map_err(|_| "space")?;
    file.persist(path).map_err(|_| "folder")?;
    Ok(())
}

impl Plan {
    pub fn fetch(
        &self,
        base: &str,
        dir: &Path,
        sums: &str,
        mut progress: impl FnMut(u64) -> Result<(), Failure>,
    ) -> Result<(), Failure> {
        space(
            fs2::available_space(dir).map_err(|_| "folder")?,
            self.total(),
        )?;
        let mut done = 0;
        for (name, size) in &self.files {
            let digest = release::digest(sums, name).map_err(|_| "invalid")?;
            download(
                &format!("{base}/{name}"),
                &dir.join(name),
                *size,
                &digest,
                &mut |n| progress(done + n),
            )?;
            done += size;
        }
        Ok(())
    }

    pub fn check(&self, dir: &Path, sums: &str) -> Result<(), Failure> {
        for (name, size) in &self.files {
            let digest = release::digest(sums, name).map_err(|_| "invalid")?;
            if !matches(&dir.join(name), *size, &digest) {
                let _ = fs::remove_file(dir.join(name));
                return Err("invalid");
            }
        }
        Ok(())
    }
}
