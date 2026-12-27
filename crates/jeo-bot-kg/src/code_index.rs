//! `LocalCodeIndex` (`semble`-style structural chunker ~750 chars, FTS5 + optional `int8_sym`
//! vectors, RRF `k=60`, definition boost `3.0x`, path penalties `0.3/0.5/0.7`, and per-file
//! saturation decay `0.3^excess`) with strict workspace/symlink/secret filtering.

use crate::vectors::{OfflineDeterministicHash, HASH_NGRAM_MODEL_ID};
use crate::{fts_escape_query, KgDb, KgError};
use jeo_bot_policy::{redact_secrets_and_pii, sha256_hex, NEVER_READ_FOLDERS};
use jeo_bot_store::{now_iso, random_hex};
use jeo_bot_types::EmbeddingProvider;
use rusqlite::params;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub const CODE_CHUNK_TARGET_CHARS: usize = 750;
pub const MAX_CODE_FILE_BYTES: u64 = 512 * 1024;
pub const CODE_RRF_K: f64 = 60.0;
pub const CODE_DEFINITION_BOOST: f64 = 3.0;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CodeIndexReport {
    pub workspace_root: String,
    pub files_indexed: usize,
    pub files_skipped: usize,
    pub chunks_indexed: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CodeSearchHit {
    pub chunk_id: String,
    pub file_path: String,
    pub symbol_name: String,
    pub is_definition: bool,
    pub start_line: usize,
    pub end_line: usize,
    pub score: f64,
    pub snippet: String,
}

#[derive(Debug, Clone)]
struct RawChunk {
    symbol_name: String,
    is_definition: bool,
    start_line: usize,
    end_line: usize,
    content_redacted: String,
}

pub fn is_excluded_code_path(rel_path: &str) -> bool {
    let lower = rel_path.to_ascii_lowercase();
    for seg in lower.split('/') {
        if NEVER_READ_FOLDERS
            .iter()
            .any(|f| f.eq_ignore_ascii_case(seg))
        {
            return true;
        }
        if seg == "target" || seg == "dist" || seg == ".jeo-bot" {
            return true;
        }
    }
    let file_name = lower.rsplit('/').next().unwrap_or(&lower);
    file_name == ".env"
        || file_name.starts_with(".env.")
        || file_name == "daemon.token"
        || file_name == "bot.json"
        || file_name == "tools.json"
        || file_name == "router.json"
        || file_name.ends_with(".pem")
        || file_name.ends_with(".key")
        || file_name.ends_with(".p12")
        || file_name.ends_with(".pfx")
        || file_name.ends_with(".db")
        || file_name.ends_with(".db-wal")
        || file_name.ends_with(".db-shm")
        || file_name.ends_with(".sqlite")
        || file_name.ends_with(".sqlite3")
        || file_name.starts_with("id_rsa")
        || file_name.starts_with("id_ed25519")
        || file_name.starts_with("id_ecdsa")
}

pub fn path_penalty(rel_path: &str) -> f64 {
    let lower = rel_path.to_ascii_lowercase();
    let segs: Vec<&str> = lower.split('/').collect();
    if segs
        .iter()
        .any(|s| matches!(*s, "tests" | "test" | "fixtures" | "__tests__" | "benches"))
        || lower.ends_with("_test.rs")
        || lower.ends_with(".test.mjs")
        || lower.ends_with(".test.ts")
    {
        0.3
    } else if segs
        .iter()
        .any(|s| matches!(*s, "docs" | "doc" | "examples" | "example"))
        || lower.ends_with(".md")
    {
        0.5
    } else if segs
        .iter()
        .any(|s| matches!(*s, "scripts" | "generated" | "gen"))
    {
        0.7
    } else {
        1.0
    }
}

fn detect_language(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("rs") => "rust",
        Some("py") => "python",
        Some("js" | "mjs" | "cjs") => "javascript",
        Some("ts" | "tsx") => "typescript",
        Some("toml") => "toml",
        Some("json") => "json",
        Some("md") => "markdown",
        Some("sh") => "shell",
        _ => "text",
    }
}

fn detect_definition_symbol(line: &str) -> Option<String> {
    let trimmed = line.trim();
    for prefix in [
        "pub fn ",
        "pub(crate) fn ",
        "fn ",
        "async fn ",
        "pub struct ",
        "struct ",
        "pub enum ",
        "enum ",
        "pub trait ",
        "trait ",
        "pub const ",
        "impl ",
        "def ",
        "class ",
        "export function ",
        "function ",
        "export class ",
        "export interface ",
        "interface ",
    ] {
        if let Some(rest) = trimmed.strip_prefix(prefix) {
            let ident: String = rest
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '_')
                .collect();
            if !ident.is_empty() {
                return Some(ident);
            }
        }
    }
    None
}

fn chunk_source(text: &str) -> Vec<RawChunk> {
    let lines: Vec<&str> = text.lines().collect();
    if lines.is_empty() {
        return Vec::new();
    }
    let mut chunks = Vec::new();
    let mut start = 0usize;
    let mut buf = String::new();
    let mut symbol = String::new();
    let mut is_def = false;

    for (idx, line) in lines.iter().enumerate() {
        let def_sym = detect_definition_symbol(line);
        let should_flush = !buf.is_empty()
            && ((def_sym.is_some() && buf.len() >= 180)
                || (buf.len() + line.len() > CODE_CHUNK_TARGET_CHARS && buf.len() >= 250));
        if should_flush {
            chunks.push(RawChunk {
                symbol_name: symbol.clone(),
                is_definition: is_def,
                start_line: start + 1,
                end_line: idx,
                content_redacted: redact_secrets_and_pii(&buf).text,
            });
            buf.clear();
            start = idx;
            symbol.clear();
            is_def = false;
        }
        if symbol.is_empty() {
            if let Some(sym) = def_sym {
                symbol = sym;
                is_def = true;
            }
        }
        buf.push_str(line);
        buf.push('\n');
    }
    if !buf.trim().is_empty() {
        chunks.push(RawChunk {
            symbol_name: symbol,
            is_definition: is_def,
            start_line: start + 1,
            end_line: lines.len(),
            content_redacted: redact_secrets_and_pii(&buf).text,
        });
    }
    chunks
}

fn walk_bounded(
    root: &Path,
    dir: &Path,
    files: &mut Vec<(PathBuf, String)>,
    skipped: &mut usize,
) -> Result<(), KgError> {
    let entries = match fs::read_dir(dir) {
        Ok(e) => e,
        Err(_) => {
            *skipped += 1;
            return Ok(());
        }
    };
    for entry in entries {
        let Ok(entry) = entry else {
            *skipped += 1;
            continue;
        };
        let path = entry.path();
        let meta = match fs::symlink_metadata(&path) {
            Ok(m) => m,
            Err(_) => {
                *skipped += 1;
                continue;
            }
        };
        if meta.file_type().is_symlink() {
            *skipped += 1;
            continue;
        }
        let rel = match path.strip_prefix(root) {
            Ok(r) => r.to_string_lossy().replace('\\', "/"),
            Err(_) => {
                *skipped += 1;
                continue;
            }
        };
        if is_excluded_code_path(&rel) {
            *skipped += 1;
            continue;
        }
        if meta.is_dir() {
            walk_bounded(root, &path, files, skipped)?;
        } else if meta.is_file() {
            if meta.len() > MAX_CODE_FILE_BYTES {
                *skipped += 1;
                continue;
            }
            files.push((path, rel));
        }
    }
    Ok(())
}

impl KgDb {
    pub fn index_workspace_code(
        &self,
        workspace_root: &Path,
        bot_slug: &str,
        embedder: Option<&dyn EmbeddingProvider>,
    ) -> Result<CodeIndexReport, KgError> {
        let canonical_root = fs::canonicalize(workspace_root)?;
        if !canonical_root.is_dir() {
            return Err(KgError::InvalidArg(format!(
                "workspace root '{}' is not a directory",
                canonical_root.display()
            )));
        }
        let mut files = Vec::new();
        let mut skipped = 0usize;
        walk_bounded(&canonical_root, &canonical_root, &mut files, &mut skipped)?;
        files.sort_by(|a, b| a.1.cmp(&b.1));

        let fallback = OfflineDeterministicHash::new();
        let active_emb: &dyn EmbeddingProvider = embedder.unwrap_or(&fallback);
        let root_str = canonical_root.to_string_lossy().to_string();
        let mut files_indexed = 0usize;
        let mut chunks_indexed = 0usize;

        for (full_path, rel_path) in files {
            let Ok(canon_file) = fs::canonicalize(&full_path) else {
                skipped += 1;
                continue;
            };
            if !canon_file.starts_with(&canonical_root) {
                skipped += 1;
                continue;
            }
            let Ok(bytes) = fs::read(&canon_file) else {
                skipped += 1;
                continue;
            };
            if bytes.contains(&0) {
                skipped += 1;
                continue;
            }
            let Ok(text) = String::from_utf8(bytes) else {
                skipped += 1;
                continue;
            };
            let file_hash = sha256_hex(text.as_bytes());
            let chunks = chunk_source(&text);
            let lang = detect_language(&canon_file);
            let mtime_secs = fs::metadata(&canon_file)
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);
            let ts = now_iso();
            let stored_path = format!("{root_str}::{rel_path}");

            // Embed chunks outside any SQLite write transaction.
            let mut prepared: Vec<(String, RawChunk, String, Option<Vec<f32>>)> =
                Vec::with_capacity(chunks.len());
            for ch in chunks {
                let cid = format!("chk-{}", random_hex(5)?);
                let ch_hash = sha256_hex(ch.content_redacted.as_bytes());
                let vec = active_emb
                    .embed(
                        &format!("{}\n{}", ch.symbol_name, ch.content_redacted),
                        Instant::now() + Duration::from_millis(500),
                    )
                    .ok();
                prepared.push((cid, ch, ch_hash, vec));
            }

            self.with_immediate("sp_code_index_file", |conn| {
                // Clean old vectors for replaced chunks before CASCADE deletes code_chunks.
                let old_ids: Vec<String> = {
                    let mut stmt =
                        conn.prepare("SELECT id FROM code_chunks WHERE file_path = ?1")?;
                    let rows = stmt.query_map(params![stored_path], |r| r.get(0))?;
                    rows.collect::<Result<Vec<_>, _>>()?
                };
                for oid in old_ids {
                    conn.execute(
                        "DELETE FROM kg_vectors WHERE target_kind = 'code_chunk' AND target_id = ?1",
                        params![oid],
                    )?;
                }
                conn.execute("DELETE FROM code_files WHERE path = ?1", params![stored_path])?;
                conn.execute(
                    "INSERT INTO code_files(path, workspace_root, content_hash, language, mtime_secs, chunk_count, indexed_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    params![stored_path, root_str, file_hash, lang, mtime_secs, prepared.len() as i64, ts],
                )?;
                Ok(())
            })?;

            let model_id = active_emb.model_id().to_string();
            for (cid, ch, ch_hash, vec_opt) in prepared {
                self.with_immediate("sp_code_index_chunk", |conn| {
                    conn.execute(
                        "INSERT INTO code_chunks(id, file_path, symbol_name, is_definition, start_line, end_line, content_redacted, content_hash)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                        params![
                            cid,
                            stored_path,
                            ch.symbol_name,
                            i64::from(ch.is_definition),
                            ch.start_line as i64,
                            ch.end_line as i64,
                            ch.content_redacted,
                            ch_hash
                        ],
                    )?;
                    Ok(())
                })?;
                if let Some(v) = vec_opt {
                    let _ =
                        self.upsert_vector("code_chunk", &cid, bot_slug, &model_id, &v, &ch_hash);
                }
                chunks_indexed += 1;
            }
            files_indexed += 1;
        }

        Ok(CodeIndexReport {
            workspace_root: root_str,
            files_indexed,
            files_skipped: skipped,
            chunks_indexed,
        })
    }

    pub fn search_code_chunks(
        &self,
        bot_slug: &str,
        query: &str,
        embedder: Option<&dyn EmbeddingProvider>,
        top_k: usize,
    ) -> Result<Vec<CodeSearchHit>, KgError> {
        if query.trim().is_empty() || top_k == 0 {
            return Ok(Vec::new());
        }
        let mut lex_ranks: BTreeMap<String, usize> = BTreeMap::new();
        let fts_q = fts_escape_query(query);
        if !fts_q.is_empty() {
            let mut stmt = self.conn.prepare(
                "SELECT c.id
                 FROM code_chunks_fts f
                 JOIN code_chunks c ON c.rowid_id = f.rowid
                 WHERE code_chunks_fts MATCH ?1
                 ORDER BY bm25(code_chunks_fts)
                 LIMIT 40",
            )?;
            let rows = stmt.query_map(params![fts_q], |r| r.get::<_, String>(0))?;
            for (rank, row) in rows.enumerate() {
                lex_ranks.entry(row?).or_insert(rank + 1);
            }
        }

        let fallback = OfflineDeterministicHash::new();
        let active_emb: &dyn EmbeddingProvider = embedder.unwrap_or(&fallback);
        let model_id = active_emb.model_id().to_string();
        let mut vec_ranks: BTreeMap<String, usize> = BTreeMap::new();
        if let Ok(qv) = active_emb.embed(query, Instant::now() + Duration::from_millis(500)) {
            for (rank, (cid, _sim)) in self
                .scan_top_k_vectors(bot_slug, "code_chunk", &model_id, &qv, 40)?
                .into_iter()
                .enumerate()
            {
                vec_ranks.insert(cid, rank + 1);
            }
        }

        let w_vec = if model_id == HASH_NGRAM_MODEL_ID {
            0.45
        } else {
            1.0
        };
        let mut all_ids = BTreeSet::new();
        all_ids.extend(lex_ranks.keys().cloned());
        all_ids.extend(vec_ranks.keys().cloned());
        let query_lower = query.to_ascii_lowercase();

        let mut scored = Vec::new();
        for cid in all_ids {
            let row: Option<(String, String, i64, i64, i64, String)> = self
                .conn
                .query_row(
                    "SELECT file_path, symbol_name, is_definition, start_line, end_line, content_redacted
                     FROM code_chunks WHERE id = ?1",
                    params![cid],
                    |r| {
                        Ok((
                            r.get(0)?,
                            r.get(1)?,
                            r.get(2)?,
                            r.get(3)?,
                            r.get(4)?,
                            r.get(5)?,
                        ))
                    },
                )
                .ok();
            let Some((raw_path, symbol_name, is_def_i, start_line, end_line, content)) = row else {
                continue;
            };
            let rel_path = raw_path
                .split_once("::")
                .map_or(raw_path.as_str(), |(_, rel)| rel)
                .to_string();
            let is_definition = is_def_i != 0;
            let mut rrf = 0.0_f64;
            if let Some(r) = lex_ranks.get(&cid) {
                rrf += 1.0 / (CODE_RRF_K + *r as f64);
            }
            if let Some(r) = vec_ranks.get(&cid) {
                rrf += w_vec / (CODE_RRF_K + *r as f64);
            }
            let def_boost = if is_definition
                && !symbol_name.is_empty()
                && query_lower.contains(&symbol_name.to_ascii_lowercase())
            {
                CODE_DEFINITION_BOOST
            } else {
                1.0
            };
            let score = rrf * def_boost * path_penalty(&rel_path);
            scored.push(CodeSearchHit {
                chunk_id: cid,
                file_path: rel_path,
                symbol_name,
                is_definition,
                start_line: start_line.max(1) as usize,
                end_line: end_line.max(1) as usize,
                score,
                snippet: content.chars().take(400).collect(),
            });
        }
        scored.sort_by(|a, b| {
            b.score
                .total_cmp(&a.score)
                .then_with(|| a.chunk_id.cmp(&b.chunk_id))
        });

        // Per-file saturation decay: `0.3^excess`.
        let mut seen_per_file: BTreeMap<String, i32> = BTreeMap::new();
        for hit in &mut scored {
            let entry = seen_per_file.entry(hit.file_path.clone()).or_insert(0);
            if *entry > 0 {
                hit.score *= 0.3_f64.powi(*entry);
            }
            *entry += 1;
        }
        scored.sort_by(|a, b| {
            b.score
                .total_cmp(&a.score)
                .then_with(|| a.chunk_id.cmp(&b.chunk_id))
        });
        scored.truncate(top_k);
        Ok(scored)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_code_index_chunking_rrf_boosts_penalties_saturation_and_security() {
        let base = std::env::temp_dir().join(format!(
            "jeo-bot-codeidx-{}",
            jeo_bot_store::random_hex(6).unwrap()
        ));
        let ws = base.join("ws");
        fs::create_dir_all(ws.join("src")).unwrap();
        fs::create_dir_all(ws.join("tests")).unwrap();
        fs::create_dir_all(ws.join("docs")).unwrap();

        let src_body = format!(
            "pub fn compute_widget_score(x: i32) -> i32 {{\n    x * 2\n}}\n{}\npub fn compute_widget_score_helper() -> i32 {{ 1 }}\n",
            "// filler line\n".repeat(40)
        );
        fs::write(ws.join("src/widget.rs"), src_body).unwrap();
        fs::write(
            ws.join("tests/widget_test.rs"),
            "fn test_it() { let _ = \"compute_widget_score\"; }\n",
        )
        .unwrap();
        fs::write(
            ws.join("docs/widget.md"),
            "Mentions compute_widget_score.\n",
        )
        .unwrap();
        // Secret file and symlink must be excluded.
        fs::write(
            ws.join(".env"),
            "OPENAI_API_KEY=sk-proj-MUSTNOTINDEX123456\n",
        )
        .unwrap();
        #[cfg(unix)]
        {
            let outside = base.join("outside.rs");
            fs::write(&outside, "pub fn secret_outside() {}\n").unwrap();
            let _ = std::os::unix::fs::symlink(&outside, ws.join("src/evil_link.rs"));
        }

        let db = KgDb::open_in_memory().unwrap();
        let report = db.index_workspace_code(&ws, "sec", None).unwrap();
        assert_eq!(report.files_indexed, 3);
        assert!(report.files_skipped >= 1);
        assert!(report.chunks_indexed >= 4);

        let hits = db
            .search_code_chunks("sec", "compute_widget_score", None, 5)
            .unwrap();
        assert!(!hits.is_empty());
        // Definition in src/ must outrank tests/ (0.3x) and docs/ (0.5x).
        assert_eq!(hits[0].file_path, "src/widget.rs");
        assert!(hits[0].is_definition);
        assert_eq!(hits[0].symbol_name, "compute_widget_score");

        // Secret file and symlink target must never appear in code_files, FTS5, or hit snippets.
        let secret_hits = db
            .search_code_chunks("sec", "MUSTNOTINDEX123456", None, 5)
            .unwrap();
        assert!(secret_hits
            .iter()
            .all(|h| !h.file_path.contains(".env") && !h.snippet.contains("MUSTNOTINDEX123456")));
        let link_hits = db
            .search_code_chunks("sec", "secret_outside", None, 5)
            .unwrap();
        assert!(link_hits
            .iter()
            .all(|h| !h.file_path.contains("evil_link") && !h.snippet.contains("secret_outside")));
        let fts_secret: i64 = db
            .conn
            .query_row(
                "SELECT COUNT(*) FROM code_chunks_fts WHERE code_chunks_fts MATCH 'MUSTNOTINDEX123456 OR secret_outside'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(fts_secret, 0);
        let indexed_bad_files: i64 = db
            .conn
            .query_row(
                "SELECT COUNT(*) FROM code_files WHERE path LIKE '%.env%' OR path LIKE '%evil_link%'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(indexed_bad_files, 0);

        let _ = fs::remove_dir_all(&base);
    }
}
