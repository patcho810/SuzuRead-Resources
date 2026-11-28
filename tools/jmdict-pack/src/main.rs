use std::{
    env,
    fs::{self, File},
    io::{BufReader, Read, Write},
    path::{Path, PathBuf},
};

use anyhow::{bail, Context, Result};
use flate2::read::GzDecoder;
use quick_xml::{events::Event, Reader};
use rusqlite::{params, Connection, Transaction};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use zip::{write::SimpleFileOptions, CompressionMethod, ZipWriter};

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Metadata {
    id: String,
    language: String,
    display_name: String,
    engine: String,
    version: String,
    archive_url: String,
    license_name: String,
    license_url: String,
    source_url: String,
    source_sha256: String,
    source_date: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CatalogEntry {
    id: String,
    kind: &'static str,
    language: String,
    display_name: String,
    engine: String,
    version: String,
    archive_url: String,
    archive_sha256: String,
    archive_bytes: u64,
    installed_bytes: u64,
    license_name: String,
    license_url: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SourceMetadata<'a> {
    schema_version: u32,
    source_url: &'a str,
    source_sha256: &'a str,
    source_date: &'a str,
    builder: &'static str,
}

#[derive(Default)]
struct Entry {
    sequence: i64,
    forms: Vec<Form>,
    senses: Vec<Sense>,
}

struct Form {
    text: String,
    kind: &'static str,
    common: bool,
}

#[derive(Default)]
struct Sense {
    pos: Vec<String>,
    glosses: Vec<Gloss>,
}

struct Gloss {
    language: String,
    text: String,
}

fn main() -> Result<()> {
    let args = env::args_os().skip(1).collect::<Vec<_>>();
    if args.len() != 4 {
        bail!("usage: jmdict-pack <JMdict.gz> <LICENSE.txt> <metadata.json> <output-dir>");
    }
    let source = PathBuf::from(&args[0]);
    let license = PathBuf::from(&args[1]);
    let metadata_path = PathBuf::from(&args[2]);
    let output = PathBuf::from(&args[3]);
    let metadata: Metadata = serde_json::from_slice(&fs::read(&metadata_path)?)
        .context("parse JMdict package metadata")?;
    validate_metadata(&metadata)?;
    if !license.is_file() {
        bail!("license file `{}` does not exist", license.display());
    }
    let digest = sha256_file(&source)?;
    if digest != metadata.source_sha256.to_ascii_lowercase() {
        bail!(
            "source SHA-256 mismatch: expected {}, got {digest}",
            metadata.source_sha256
        );
    }

    fs::create_dir_all(&output)?;
    let database = output.join("jmdict.sqlite3");
    if database.exists() {
        fs::remove_file(&database)?;
    }
    build_database(&source, &database, &metadata)?;

    let source_json = serde_json::to_vec_pretty(&SourceMetadata {
        schema_version: 1,
        source_url: &metadata.source_url,
        source_sha256: &metadata.source_sha256,
        source_date: &metadata.source_date,
        builder: concat!("jmdict-pack/", env!("CARGO_PKG_VERSION")),
    })?;
    let archive = output.join(format!("{}-{}.zip", metadata.id, metadata.version));
    let installed_bytes = write_archive(&database, &license, &source_json, &archive)?;
    let archive_bytes = fs::metadata(&archive)?.len();
    let archive_sha256 = sha256_file(&archive)?;
    let entry = CatalogEntry {
        id: metadata.id,
        kind: "lexicon",
        language: metadata.language,
        display_name: metadata.display_name,
        engine: metadata.engine,
        version: metadata.version,
        archive_url: metadata.archive_url,
        archive_sha256,
        archive_bytes,
        installed_bytes,
        license_name: metadata.license_name,
        license_url: metadata.license_url,
    };
    fs::write(
        output.join("catalog-entry.json"),
        serde_json::to_vec_pretty(&entry)?,
    )?;
    fs::remove_file(database)?;
    println!("archive: {}", archive.display());
    println!(
        "catalog entry: {}",
        output.join("catalog-entry.json").display()
    );
    Ok(())
}

fn validate_metadata(value: &Metadata) -> Result<()> {
    if value.engine != "jmdict-sqlite" || value.language != "ja" {
        bail!("JMdict packages require engine=jmdict-sqlite and language=ja");
    }
    for (label, component) in [("id", &value.id), ("version", &value.version)] {
        if component.is_empty()
            || !component
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
        {
            bail!("{label} contains unsafe characters");
        }
    }
    if value.source_sha256.len() != 64
        || !value
            .source_sha256
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit())
    {
        bail!("sourceSha256 must contain 64 hexadecimal characters");
    }
    for (label, url) in [
        ("archiveUrl", &value.archive_url),
        ("licenseUrl", &value.license_url),
        ("sourceUrl", &value.source_url),
    ] {
        if !url.starts_with("https://") {
            bail!("{label} must use HTTPS");
        }
    }
    Ok(())
}

fn build_database(source: &Path, destination: &Path, metadata: &Metadata) -> Result<()> {
    let mut connection = Connection::open(destination)?;
    connection.execute_batch(
        "PRAGMA journal_mode=OFF;
         PRAGMA synchronous=OFF;
         CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
         CREATE TABLE entries (sequence INTEGER PRIMARY KEY, common INTEGER NOT NULL);
         CREATE TABLE forms (
           entry_sequence INTEGER NOT NULL,
           text TEXT NOT NULL,
           kind TEXT NOT NULL CHECK(kind IN ('headword', 'reading')),
           common INTEGER NOT NULL,
           ordinal INTEGER NOT NULL
         );
         CREATE TABLE senses (
           id INTEGER PRIMARY KEY,
           entry_sequence INTEGER NOT NULL,
           ordinal INTEGER NOT NULL
         );
         CREATE TABLE sense_pos (sense_id INTEGER NOT NULL, value TEXT NOT NULL, ordinal INTEGER NOT NULL);
         CREATE TABLE glosses (
           sense_id INTEGER NOT NULL,
           language TEXT NOT NULL,
           text TEXT NOT NULL,
           ordinal INTEGER NOT NULL
         );",
    )?;
    let transaction = connection.transaction()?;
    transaction.execute("INSERT INTO meta VALUES ('schema_version', '1')", [])?;
    transaction.execute(
        "INSERT INTO meta VALUES ('source_date', ?)",
        [&metadata.source_date],
    )?;
    parse_jmdict(source, &transaction)?;
    transaction.commit()?;
    connection.execute_batch(
        "CREATE INDEX idx_forms_text ON forms(text, kind, entry_sequence);
         CREATE INDEX idx_forms_entry ON forms(entry_sequence, common DESC, ordinal);
         CREATE INDEX idx_senses_entry ON senses(entry_sequence, ordinal);
         CREATE INDEX idx_pos_sense ON sense_pos(sense_id, ordinal);
         CREATE INDEX idx_glosses_sense_language ON glosses(sense_id, language, ordinal);
         ANALYZE;
         PRAGMA optimize;",
    )?;
    let check: String = connection.query_row("PRAGMA quick_check", [], |row| row.get(0))?;
    if check != "ok" {
        bail!("generated SQLite failed quick_check: {check}");
    }
    Ok(())
}

fn parse_jmdict(source: &Path, transaction: &Transaction<'_>) -> Result<()> {
    let file = File::open(source)?;
    let decoder = GzDecoder::new(BufReader::new(file));
    let mut reader = Reader::from_reader(BufReader::new(decoder));
    reader.config_mut().trim_text(true);
    let mut buffer = Vec::new();
    let mut tag = Vec::<u8>::new();
    let mut entry: Option<Entry> = None;
    let mut form: Option<Form> = None;
    let mut sense: Option<Sense> = None;
    let mut gloss_language = "eng".to_string();
    let mut sense_id = 1_i64;

    loop {
        match reader.read_event_into(&mut buffer)? {
            Event::Start(event) => {
                tag = event.name().as_ref().to_vec();
                match tag.as_slice() {
                    b"entry" => entry = Some(Entry::default()),
                    b"k_ele" => {
                        form = Some(Form {
                            text: String::new(),
                            kind: "headword",
                            common: false,
                        })
                    }
                    b"r_ele" => {
                        form = Some(Form {
                            text: String::new(),
                            kind: "reading",
                            common: false,
                        })
                    }
                    b"sense" => sense = Some(Sense::default()),
                    b"gloss" => {
                        gloss_language = event
                            .attributes()
                            .filter_map(std::result::Result::ok)
                            .find(|attribute| attribute.key.as_ref() == b"xml:lang")
                            .map(|attribute| {
                                attribute.unescape_value().map(|value| value.into_owned())
                            })
                            .transpose()?
                            .unwrap_or_else(|| "eng".to_string());
                    }
                    _ => {}
                }
            }
            Event::Text(text) => {
                let decoded = text.decode()?.into_owned();
                match tag.as_slice() {
                    b"ent_seq" => {
                        if let Some(value) = entry.as_mut() {
                            value.sequence = decoded.parse()?;
                        }
                    }
                    b"keb" | b"reb" => {
                        if let Some(value) = form.as_mut() {
                            value.text = quick_xml::escape::unescape(&decoded)?.into_owned();
                        }
                    }
                    b"ke_pri" | b"re_pri" => {
                        if let Some(value) = form.as_mut() {
                            value.common = true;
                        }
                    }
                    b"pos" => {
                        if let Some(value) = sense.as_mut() {
                            value.pos.push(entity_code(&decoded));
                        }
                    }
                    b"gloss" => {
                        if let Some(value) = sense.as_mut() {
                            value.glosses.push(Gloss {
                                language: gloss_language.clone(),
                                text: quick_xml::escape::unescape(&decoded)?.into_owned(),
                            });
                        }
                    }
                    _ => {}
                }
            }
            Event::GeneralRef(reference) => {
                if tag.as_slice() == b"pos" {
                    if let Some(value) = sense.as_mut() {
                        value.pos.push(reference.decode()?.into_owned());
                    }
                }
            }
            Event::End(event) => {
                match event.name().as_ref() {
                    b"k_ele" | b"r_ele" => {
                        if let (Some(target), Some(value)) = (entry.as_mut(), form.take()) {
                            if !value.text.is_empty() {
                                target.forms.push(value);
                            }
                        }
                    }
                    b"sense" => {
                        if let (Some(target), Some(value)) = (entry.as_mut(), sense.take()) {
                            target.senses.push(value);
                        }
                    }
                    b"entry" => {
                        if let Some(value) = entry.take() {
                            insert_entry(transaction, value, &mut sense_id)?;
                        }
                    }
                    _ => {}
                }
                tag.clear();
            }
            Event::Eof => break,
            _ => {}
        }
        buffer.clear();
    }
    Ok(())
}

fn insert_entry(transaction: &Transaction<'_>, entry: Entry, sense_id: &mut i64) -> Result<()> {
    if entry.sequence == 0 || entry.forms.is_empty() {
        return Ok(());
    }
    let common = entry.forms.iter().any(|form| form.common);
    transaction.execute(
        "INSERT INTO entries (sequence, common) VALUES (?, ?)",
        params![entry.sequence, i64::from(common)],
    )?;
    for (ordinal, form) in entry.forms.into_iter().enumerate() {
        transaction.execute(
            "INSERT INTO forms VALUES (?, ?, ?, ?, ?)",
            params![
                entry.sequence,
                form.text,
                form.kind,
                i64::from(form.common),
                ordinal as i64
            ],
        )?;
    }
    for (ordinal, sense) in entry.senses.into_iter().enumerate() {
        let current_id = *sense_id;
        *sense_id += 1;
        transaction.execute(
            "INSERT INTO senses VALUES (?, ?, ?)",
            params![current_id, entry.sequence, ordinal as i64],
        )?;
        for (pos_ordinal, pos) in sense.pos.into_iter().enumerate() {
            transaction.execute(
                "INSERT INTO sense_pos VALUES (?, ?, ?)",
                params![current_id, pos, pos_ordinal as i64],
            )?;
        }
        for (gloss_ordinal, gloss) in sense.glosses.into_iter().enumerate() {
            transaction.execute(
                "INSERT INTO glosses VALUES (?, ?, ?, ?)",
                params![current_id, gloss.language, gloss.text, gloss_ordinal as i64],
            )?;
        }
    }
    Ok(())
}

fn entity_code(value: &str) -> String {
    value
        .trim()
        .trim_start_matches('&')
        .trim_end_matches(';')
        .to_string()
}

fn write_archive(database: &Path, license: &Path, source: &[u8], output: &Path) -> Result<u64> {
    let file = File::create(output)?;
    let mut zip = ZipWriter::new(file);
    let options = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .unix_permissions(0o644);
    let files = [
        ("jmdict.sqlite3", fs::read(database)?),
        ("LICENSE.txt", fs::read(license)?),
        ("SOURCE.json", source.to_vec()),
    ];
    let installed_bytes = files.iter().map(|(_, bytes)| bytes.len() as u64).sum();
    for (name, bytes) in files {
        zip.start_file(name, options)?;
        zip.write_all(&bytes)?;
    }
    zip.finish()?;
    Ok(installed_bytes)
}

fn sha256_file(path: &Path) -> Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = [0_u8; 64 * 1024];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::{write::GzEncoder, Compression};
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn builds_multilingual_index_from_small_fixture() {
        let suffix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("jmdict-pack-test-{suffix}"));
        fs::create_dir_all(&root).unwrap();
        let source = root.join("JMdict.gz");
        let database = root.join("jmdict.sqlite3");
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE JMdict [<!ENTITY n "noun">]>
<JMdict><entry><ent_seq>1001</ent_seq>
<k_ele><keb>日本語</keb><ke_pri>ichi1</ke_pri></k_ele>
<r_ele><reb>にほんご</reb><re_pri>ichi1</re_pri></r_ele>
<sense><pos>&n;</pos><gloss>Japanese language</gloss><gloss xml:lang="ger">japanische Sprache</gloss></sense>
</entry></JMdict>"#;
        let mut encoder = GzEncoder::new(File::create(&source).unwrap(), Compression::default());
        encoder.write_all(xml.as_bytes()).unwrap();
        encoder.finish().unwrap();
        let metadata = Metadata {
            id: "ja-jmdict".into(),
            language: "ja".into(),
            display_name: "JMdict".into(),
            engine: "jmdict-sqlite".into(),
            version: "20260718.1".into(),
            archive_url: "https://github.com/example/jmdict.zip".into(),
            license_name: "EDRDG".into(),
            license_url: "https://github.com/example/LICENSE.txt".into(),
            source_url: "https://www.edrdg.org/pub/Nihongo/JMdict.gz".into(),
            source_sha256: sha256_file(&source).unwrap(),
            source_date: "2026-07-18".into(),
        };
        build_database(&source, &database, &metadata).unwrap();
        let connection = Connection::open(database).unwrap();
        let count: i64 = connection
            .query_row("SELECT COUNT(*) FROM entries", [], |row| row.get(0))
            .unwrap();
        let pos: String = connection
            .query_row("SELECT value FROM sense_pos", [], |row| row.get(0))
            .unwrap();
        let german: String = connection
            .query_row(
                "SELECT text FROM glosses WHERE language = 'ger'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(count, 1);
        assert_eq!(pos, "n");
        assert_eq!(german, "japanische Sprache");
        drop(connection);
        fs::remove_dir_all(root).unwrap();
    }
}
