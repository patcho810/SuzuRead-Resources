"""Build a deterministic, offline-installable English lexicon using only Python stdlib."""
import argparse
import csv
import hashlib
import json
from pathlib import Path
import sqlite3
import unicodedata
import zipfile

REVISION = "bc015ed2e24a7abef49fc6dbbb7fe32c1dadaf8b"
VERSION = "20250328.1"
SOURCE_SHA256 = "1a6947e04785db63613a92e14903cdae7954f7e84860b10e68e5c7cbb3f9c3cf"


def normalize(value):
    return unicodedata.normalize("NFKC", value).replace("’", "'").lower().strip()


def build(source, license_path, output):
    source_hash = hashlib.sha256(source.read_bytes()).hexdigest()
    if source_hash != SOURCE_SHA256:
        raise ValueError("CSV checksum does not match the pinned ECDICT revision")
    output.mkdir(parents=True, exist_ok=True)
    database = output / "ecdict.sqlite3"
    if database.exists():
        raise ValueError("Output database already exists; use a fresh output directory")
    db = sqlite3.connect(database)
    db.executescript("""
        CREATE TABLE meta(key TEXT PRIMARY KEY, value TEXT NOT NULL);
        INSERT INTO meta VALUES ('schema_version','1');
        CREATE TABLE entries(id INTEGER PRIMARY KEY, word TEXT NOT NULL, normalized TEXT NOT NULL,
          phonetic TEXT NOT NULL, definition TEXT NOT NULL, translation TEXT NOT NULL, pos TEXT NOT NULL,
          exchange TEXT NOT NULL);
        CREATE TABLE forms(form TEXT NOT NULL, entry_id INTEGER NOT NULL,
          PRIMARY KEY(form,entry_id));
    """)
    with source.open(encoding="utf-8-sig", newline="") as handle:
        for row in csv.DictReader(handle):
            word = row["word"].strip()
            if not word:
                continue
            fields = [row.get(k, "").replace("\\n", "\n") for k in
                      ("phonetic", "definition", "translation", "pos", "exchange")]
            entry = db.execute("INSERT INTO entries(word,normalized,phonetic,definition,translation,pos,exchange) VALUES (?,?,?,?,?,?,?)",
                               (word, normalize(word), *fields)).lastrowid
            for exchange in row.get("exchange", "").split("/"):
                kind, sep, form = exchange.partition(":")
                if sep and kind in ("p", "d", "i", "3", "r", "t", "s") and form.strip():
                    db.execute("INSERT OR IGNORE INTO forms VALUES (?,?)", (normalize(form), entry))
    db.execute("CREATE INDEX entry_word ON entries(normalized)")
    db.commit()
    count = db.execute("SELECT count(*) FROM entries").fetchone()[0]
    assert db.execute("PRAGMA quick_check").fetchone()[0] == "ok"
    for word in ("hello", "give", "take", "tooth"):
        assert db.execute("SELECT 1 FROM entries WHERE normalized=?", (word,)).fetchone(), word
    db.close()
    metadata = {"schemaVersion": 1, "engine": "ecdict-sqlite", "language": "en", "version": VERSION,
                "sourceUrl": f"https://raw.githubusercontent.com/skywind3000/ECDICT/{REVISION}/ecdict.csv",
                "sourceSha256": source_hash, "sourceRevision": REVISION, "entries": count,
                "licenseName": "MIT", "licenseUrl": f"https://github.com/skywind3000/ECDICT/blob/{REVISION}/LICENSE"}
    source_json = json.dumps(metadata, ensure_ascii=False, indent=2).encode("utf-8")
    archive = output / f"en-ecdict-{VERSION}.zip"
    with zipfile.ZipFile(archive, "w", compression=zipfile.ZIP_DEFLATED) as package:
        for name, data in (("ecdict.sqlite3", database.read_bytes()), ("LICENSE.txt", license_path.read_bytes()), ("SOURCE.json", source_json)):
            info = zipfile.ZipInfo(name, date_time=(2025, 3, 28, 0, 0, 0))
            info.compress_type = zipfile.ZIP_DEFLATED
            package.writestr(info, data)
    (output / "SOURCE.json").write_bytes(source_json)
    checksum = hashlib.sha256(archive.read_bytes()).hexdigest()
    (output / "SHA256.txt").write_text(f"{checksum}  {archive.name}\n", encoding="utf-8")
    print(json.dumps({"entries": count, "archive": str(archive), "sha256": checksum}))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path)
    parser.add_argument("license", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    build(args.source, args.license, args.output)
