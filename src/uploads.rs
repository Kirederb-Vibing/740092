//! Write one multipart file directly, or package a batch into a single stored ZIP.
//! The async reader and blocking ZIP writer share a bounded queue of chunks.
use super::*;
use axum::{body::Bytes, extract::multipart::Field};
use std::collections::HashSet;
use std::io::{BufWriter, Write};
use tokio::{io::AsyncWriteExt, sync::mpsc};
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

fn filename(field: &Field<'_>) -> Result<String> {
    if field.name() != Some("file") {
        return Err(BAD);
    }
    let raw = field.file_name().ok_or(BAD)?.rsplit(['/', '\\']).next().unwrap_or("");
    let mut name = String::new();
    for c in raw
        .chars()
        .filter(|c| !c.is_control() && !matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
    {
        if name.len() + c.len_utf8() > 200 {
            break;
        }
        name.push(if r#":*?"<>|"#.contains(c) { '_' } else { c });
    }
    let name = name.trim().trim_end_matches(['.', ' ']);
    if name.is_empty() {
        return Ok("fil".into());
    }
    Ok(name.into())
}

fn unique(name: String, names: &mut HashSet<String>) -> String {
    if names.insert(name.to_lowercase()) {
        return name;
    }
    let (base, ext) = match name.rfind('.') {
        Some(i) if i > 0 => name.split_at(i),
        _ => (name.as_str(), ""),
    };
    let mut number = 2;
    loop {
        let candidate = format!("{base} ({number}){ext}");
        if names.insert(candidate.to_lowercase()) {
            return candidate;
        }
        number += 1;
    }
}

enum Part {
    Start(String),
    Data(Bytes),
}

fn archive(file: std::fs::File, mut parts: mpsc::Receiver<Part>, large: bool) -> Result<i64> {
    let mut zip = ZipWriter::new(BufWriter::new(file));
    let options = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Stored)
        .large_file(large);
    let mut names = HashSet::new();
    while let Some(part) = parts.blocking_recv() {
        match part {
            Part::Start(name) => zip
                .start_file(unique(name, &mut names), options)
                .map_err(|_| INTERNAL)?,
            Part::Data(chunk) => zip.write_all(&chunk)?,
        }
    }
    let mut out = zip.finish().map_err(|_| INTERNAL)?;
    out.flush()?;
    out.get_ref().sync_data()?;
    Ok(out.get_ref().metadata()?.len() as i64)
}

pub async fn next(data: &mut Multipart) -> Result<Option<Field<'_>>> {
    tokio::time::timeout(Duration::from_secs(30), data.next_field())
        .await
        .map_err(|_| BAD)?
        .map_err(|_| BAD)
}

async fn chunk(field: &mut Field<'_>, left: &mut i64) -> Result<Option<Bytes>> {
    let b = tokio::time::timeout(Duration::from_secs(90), field.chunk())
        .await
        .map_err(|_| BAD)?
        .map_err(|_| BAD)?;
    if let Some(bytes) = &b {
        *left -= bytes.len() as i64;
        if *left < 0 {
            return Err(TOO_BIG);
        }
    }
    Ok(b)
}

pub async fn write(data: &mut Multipart, out: fs::File, count: usize, limit: i64) -> Result<(String, i64)> {
    let mut left = limit;
    if count == 1 {
        let mut file = next(data).await?.ok_or(BAD)?;
        let name = filename(&file)?;
        let mut out = out;
        while let Some(b) = chunk(&mut file, &mut left).await? {
            out.write_all(&b).await?;
        }
        drop(file);
        if next(data).await?.is_some() {
            return Err(BAD);
        }
        out.flush().await?;
        out.sync_data().await?;
        return Ok((name, limit - left));
    }
    if !(2..=100).contains(&count) {
        return Err(BAD);
    }
    let (tx, rx) = mpsc::channel(4);
    let file = out.into_std().await;
    let writer = tokio::task::spawn_blocking(move || archive(file, rx, limit >= u32::MAX as i64));
    for _ in 0..count {
        let mut file = next(data).await?.ok_or(BAD)?;
        tx.send(Part::Start(filename(&file)?)).await.map_err(|_| INTERNAL)?;
        while let Some(b) = chunk(&mut file, &mut left).await? {
            tx.send(Part::Data(b)).await.map_err(|_| INTERNAL)?;
        }
    }
    drop(tx);
    let size = writer.await.map_err(|_| INTERNAL)??;
    if next(data).await?.is_some() {
        return Err(BAD);
    }
    Ok((format!("PocketKit-{count}.zip"), size))
}
