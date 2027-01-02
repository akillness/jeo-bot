//! `LocalCodeIndex` (`semble`-style structural chunker ~750 chars, FTS5 + optional `int8_sym`
//! vectors, RRF `k=60`, definition boost `3.0x`, path penalties `0.3/0.5/0.7`, and per-file
//! saturation decay `0.3^excess`) with strict workspace/symlink/secret filtering.

use crate::vectors::{OfflineDeterministicHash, HASH_NGRAM_MODEL_ID};
use crate::{fts_escape_query, KgDb, KgError};
use jeo_bot_policy::{
    is_never_read_import_path, redact_secrets_and_pii_preserving_lines, sha256_hex,
    NEVER_READ_FOLDERS,
};
use jeo_bot_store::{now_iso, random_hex};
use jeo_bot_types::EmbeddingProvider;
use rusqlite::{params, OptionalExtension};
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
    if is_never_read_import_path(Path::new(rel_path)) {
        return true;
    }
    let lower = rel_path.to_ascii_lowercase();
    for seg in lower.split('/') {
        if NEVER_READ_FOLDERS
            .iter()
            .any(|f| f.eq_ignore_ascii_case(seg))
        {
            return true;
        }
        if seg == "target" || seg == "dist" || seg == ".jeobts" || seg == ".jeo-bot" {
            return true;
        }
    }
    let file_name = lower.rsplit('/').next().unwrap_or(&lower);
    file_name == ".env"
        || file_name.starts_with(".env.")
        || file_name == ".envrc"
        || file_name.ends_with(".env")
        || file_name == "daemon.token"
        || file_name == "proxy.token"
        || (file_name.starts_with("ui-") && file_name.ends_with(".token"))
        || file_name == "bot.json"
        || file_name == "tools.json"
        || file_name == "router.json"
        || file_name == "jev.json"
        || file_name == "team.json"
        || file_name == "hosting.json"
        || file_name.ends_with(".pem")
        || file_name.ends_with(".key")
        || file_name.ends_with(".crt")
        || file_name.ends_with(".der")
        || file_name.ends_with(".keystore")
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
        || (file_name.starts_with("service-account") && file_name.ends_with(".json"))
        || (file_name.contains("service_account") && file_name.ends_with(".json"))
        || file_name.ends_with(".tfstate")
        || file_name.contains(".tfstate.")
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
    if let Some(rest) = trimmed.strip_prefix("impl<") {
        let mut depth = 1usize;
        let mut after_idx = None;
        for (idx, ch) in rest.char_indices() {
            match ch {
                '<' => depth += 1,
                '>' => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        after_idx = Some(idx + 1);
                        break;
                    }
                }
                _ => {}
            }
        }
        if let Some(idx) = after_idx {
            let after = rest[idx..].trim_start();
            let ident: String = after
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '_')
                .collect();
            if !ident.is_empty() {
                return Some(ident);
            }
        }
    }
    for prefix in [
        "pub(crate) async fn ",
        "pub(super) async fn ",
        "pub async fn ",
        "pub(crate) const fn ",
        "pub const fn ",
        "pub(super) fn ",
        "pub(crate) fn ",
        "pub fn ",
        "async fn ",
        "fn ",
        "pub(crate) type ",
        "pub type ",
        "type ",
        "pub(crate) struct ",
        "pub struct ",
        "struct ",
        "pub(crate) enum ",
        "pub enum ",
        "enum ",
        "pub trait ",
        "trait ",
        "pub const ",
        "impl ",
        "async def ",
        "def ",
        "class ",
        "export default function ",
        "export async function ",
        "export function ",
        "async function ",
        "function ",
        "export const ",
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

fn contains_ident_token(haystack_lower: &str, needle_lower: &str) -> bool {
    let is_ident_char = |c: char| c.is_alphanumeric() || c == '_';
    let mut cursor = 0usize;
    while let Some(rel) = haystack_lower[cursor..].find(needle_lower) {
        let start = cursor + rel;
        let end = start + needle_lower.len();
        let prev_ok = haystack_lower[..start]
            .chars()
            .next_back()
            .is_none_or(|c| !is_ident_char(c));
        let next_ok = haystack_lower[end..]
            .chars()
            .next()
            .is_none_or(|c| !is_ident_char(c));
        if prev_ok && next_ok {
            return true;
        }
        let step = haystack_lower[start..]
            .chars()
            .next()
            .map_or(1, char::len_utf8);
        cursor = start + step;
    }
    false
}

fn chunk_source(redacted_text: &str) -> Vec<RawChunk> {
    let body = redacted_text
        .strip_suffix("\r\n")
        .or_else(|| redacted_text.strip_suffix('\n'))
        .unwrap_or(redacted_text);
    if body.is_empty() {
        return Vec::new();
    }
    let lines: Vec<&str> = body.split('\n').collect();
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
            && ((def_sym.is_some()
                && (buf.len() >= 180 || (!buf.trim().is_empty() && idx > start + 2)))
                || (buf.len() + line.len() > CODE_CHUNK_TARGET_CHARS && buf.len() >= 250));
        if should_flush {
            chunks.push(RawChunk {
                symbol_name: symbol.clone(),
                is_definition: is_def,
                start_line: start + 1,
                end_line: idx,
                content_redacted: buf.clone(),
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
            content_redacted: buf,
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
        let model_id = active_emb.model_id().to_string();
        let root_str = canonical_root.to_string_lossy().to_string();
        let mut files_indexed = 0usize;
        let mut chunks_indexed = 0usize;

        // M6: Track existing indexed files for `(bot_slug, workspace_root)` to skip unchanged
        // files (keeping chunk IDs stable) and prune deleted/newly-excluded files.
        let existing_files: BTreeMap<String, (String, i64, usize)> = {
            let mut stmt = self.conn.prepare(
                "SELECT path, content_hash, mtime_secs, chunk_count
                 FROM code_files WHERE bot_slug = ?1 AND workspace_root = ?2",
            )?;
            let rows = stmt.query_map(params![bot_slug, root_str], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    (
                        r.get::<_, String>(1)?,
                        r.get::<_, i64>(2)?,
                        r.get::<_, i64>(3)?.max(0) as usize,
                    ),
                ))
            })?;
            rows.collect::<Result<BTreeMap<_, _>, _>>()?
        };
        let mut seen_stored_paths: BTreeSet<String> = BTreeSet::new();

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
            let mtime_secs = fs::metadata(&canon_file)
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);
            let stored_path = format!("{bot_slug}::{root_str}::{rel_path}");
            seen_stored_paths.insert(stored_path.clone());

            if let Some((prev_hash, prev_mtime, prev_chunks)) = existing_files.get(&stored_path) {
                if *prev_hash == file_hash && *prev_mtime == mtime_secs {
                    let has_chunks_and_vecs: bool = self
                        .conn
                        .query_row(
                            "SELECT COUNT(*) FROM code_chunks c
                             WHERE c.bot_slug = ?1 AND c.file_path = ?2
                               AND EXISTS (
                                   SELECT 1 FROM kg_vectors v
                                   WHERE v.target_kind = 'code_chunk' AND v.target_id = c.id
                                     AND v.bot_slug = ?1 AND v.model_id = ?3
                               )",
                            params![bot_slug, stored_path, model_id],
                            |r| r.get::<_, i64>(0),
                        )
                        .unwrap_or(0) as usize
                        == *prev_chunks;
                    if has_chunks_and_vecs || *prev_chunks == 0 {
                        files_indexed += 1;
                        chunks_indexed += *prev_chunks;
                        continue;
                    }
                }
            }

            let _ = self.ensure_quota_headroom()?;
            // H4 + R2-L6 + R3-M2: Whole-text multi-line redaction preserving exact 1:1 line numbers.
            let redacted_text = redact_secrets_and_pii_preserving_lines(&text).text;
            let chunks = chunk_source(&redacted_text);
            let lang = detect_language(&canon_file);
            let ts = now_iso();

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
                        conn.prepare("SELECT id FROM code_chunks WHERE bot_slug = ?1 AND file_path = ?2")?;
                    let rows = stmt.query_map(params![bot_slug, stored_path], |r| r.get(0))?;
                    rows.collect::<Result<Vec<_>, _>>()?
                };
                for oid in old_ids {
                    conn.execute(
                        "DELETE FROM kg_vectors WHERE bot_slug = ?1 AND target_kind = 'code_chunk' AND target_id = ?2",
                        params![bot_slug, oid],
                    )?;
                }
                conn.execute(
                    "DELETE FROM code_files WHERE bot_slug = ?1 AND path = ?2",
                    params![bot_slug, stored_path],
                )?;
                conn.execute(
                    "INSERT INTO code_files(path, bot_slug, workspace_root, content_hash, language, mtime_secs, chunk_count, indexed_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                    params![stored_path, bot_slug, root_str, file_hash, lang, mtime_secs, prepared.len() as i64, ts],
                )?;
                Ok(())
            })?;

            for (cid, ch, ch_hash, vec_opt) in prepared {
                self.with_immediate("sp_code_index_chunk", |conn| {
                    conn.execute(
                        "INSERT INTO code_chunks(id, bot_slug, file_path, symbol_name, is_definition, start_line, end_line, content_redacted, content_hash)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                        params![
                            cid,
                            bot_slug,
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

        // M6: Prune files deleted or newly excluded since the last index pass.
        for stale_path in existing_files.keys() {
            if seen_stored_paths.contains(stale_path) {
                continue;
            }
            self.with_immediate("sp_code_prune_file", |conn| {
                let old_ids: Vec<String> = {
                    let mut stmt = conn.prepare(
                        "SELECT id FROM code_chunks WHERE bot_slug = ?1 AND file_path = ?2",
                    )?;
                    let rows = stmt.query_map(params![bot_slug, stale_path], |r| r.get(0))?;
                    rows.collect::<Result<Vec<_>, _>>()?
                };
                for oid in old_ids {
                    conn.execute(
                        "DELETE FROM kg_vectors WHERE bot_slug = ?1 AND target_kind = 'code_chunk' AND target_id = ?2",
                        params![bot_slug, oid],
                    )?;
                }
                conn.execute(
                    "DELETE FROM code_files WHERE bot_slug = ?1 AND path = ?2",
                    params![bot_slug, stale_path],
                )?;
                Ok(())
            })?;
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
        self.search_code_chunks_in_workspace(bot_slug, None, query, embedder, top_k)
    }

    pub fn search_code_chunks_in_workspace(
        &self,
        bot_slug: &str,
        workspace_root: Option<&Path>,
        query: &str,
        embedder: Option<&dyn EmbeddingProvider>,
        top_k: usize,
    ) -> Result<Vec<CodeSearchHit>, KgError> {
        if query.trim().is_empty() || top_k == 0 {
            return Ok(Vec::new());
        }
        let ws_filter = workspace_root.map(|p| {
            fs::canonicalize(p)
                .unwrap_or_else(|_| p.to_path_buf())
                .to_string_lossy()
                .to_string()
        });
        let mut lex_ranks: BTreeMap<String, usize> = BTreeMap::new();
        let fts_q = fts_escape_query(query);
        if !fts_q.is_empty() {
            // H5: Strictly scope lexical FTS5 results by bot_slug (and optional workspace_root).
            if let Some(ref ws) = ws_filter {
                let mut stmt = self.conn.prepare(
                    "SELECT c.id
                     FROM code_chunks_fts f
                     JOIN code_chunks c ON c.rowid_id = f.rowid
                     JOIN code_files cf ON cf.path = c.file_path
                     WHERE code_chunks_fts MATCH ?1 AND c.bot_slug = ?2 AND cf.workspace_root = ?3
                     ORDER BY bm25(code_chunks_fts)
                     LIMIT 40",
                )?;
                let rows =
                    stmt.query_map(params![fts_q, bot_slug, ws], |r| r.get::<_, String>(0))?;
                for (rank, row) in rows.enumerate() {
                    lex_ranks.entry(row?).or_insert(rank + 1);
                }
            } else {
                let mut stmt = self.conn.prepare(
                    "SELECT c.id
                     FROM code_chunks_fts f
                     JOIN code_chunks c ON c.rowid_id = f.rowid
                     WHERE code_chunks_fts MATCH ?1 AND c.bot_slug = ?2
                     ORDER BY bm25(code_chunks_fts)
                     LIMIT 40",
                )?;
                let rows = stmt.query_map(params![fts_q, bot_slug], |r| r.get::<_, String>(0))?;
                for (rank, row) in rows.enumerate() {
                    lex_ranks.entry(row?).or_insert(rank + 1);
                }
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
            let row: Option<(String, String, i64, i64, i64, String, String)> = self
                .conn
                .query_row(
                    "SELECT c.file_path, c.symbol_name, c.is_definition, c.start_line, c.end_line,
                            c.content_redacted, cf.workspace_root
                     FROM code_chunks c
                     JOIN code_files cf ON cf.path = c.file_path
                     WHERE c.id = ?1 AND c.bot_slug = ?2",
                    params![cid, bot_slug],
                    |r| {
                        Ok((
                            r.get(0)?,
                            r.get(1)?,
                            r.get(2)?,
                            r.get(3)?,
                            r.get(4)?,
                            r.get(5)?,
                            r.get(6)?,
                        ))
                    },
                )
                .optional()?;
            let Some((raw_path, symbol_name, is_def_i, start_line, end_line, content, ws_root)) =
                row
            else {
                continue;
            };
            if let Some(ref want_ws) = ws_filter {
                if ws_root != *want_ws {
                    continue;
                }
            }
            let rel_path = {
                let mut parts = raw_path.splitn(3, "::");
                let p0 = parts.next();
                let p1 = parts.next();
                let p2 = parts.next();
                match (p0, p1, p2) {
                    (_, _, Some(rel)) => rel.to_string(),
                    (_, Some(rel), None) => rel.to_string(),
                    _ => raw_path.clone(),
                }
            };
            let is_definition = is_def_i != 0;
            let mut rrf = 0.0_f64;
            if let Some(r) = lex_ranks.get(&cid) {
                rrf += 1.0 / (CODE_RRF_K + *r as f64);
            }
            if let Some(r) = vec_ranks.get(&cid) {
                rrf += w_vec / (CODE_RRF_K + *r as f64);
            }
            let def_boost = if is_definition
                && symbol_name.len() >= 2
                && contains_ident_token(&query_lower, &symbol_name.to_ascii_lowercase())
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
    fn private_settings_files_are_never_indexed() {
        for name in [
            "router.json",
            "jev.json",
            "team.json",
            "hosting.json",
            "daemon.token",
            "ui-4789.token",
            "proxy.token",
        ] {
            assert!(is_excluded_code_path(name), "{name}");
            assert!(is_excluded_code_path(&format!("nested/{name}")), "{name}");
        }
        assert!(!is_excluded_code_path("src/team.rs"));
    }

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

    #[test]
    fn h4_h5_m6_whole_file_pem_redaction_deny_list_bot_isolation_and_prune() {
        let base = std::env::temp_dir().join(format!(
            "jeo-bot-codeidx-p2-{}",
            jeo_bot_store::random_hex(6).unwrap()
        ));
        let ws_sec = base.join("ws_sec");
        let ws_other = base.join("ws_other");
        fs::create_dir_all(ws_sec.join("src")).unwrap();
        fs::create_dir_all(ws_other.join("src")).unwrap();

        // H4: PEM key spanning > 1,200 chars across multiple chunks must be redacted before chunking.
        let pem_lines = (0..30)
            .map(|i| format!("PEMBODYSECRET{i:02}ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789"))
            .collect::<Vec<_>>()
            .join("\n");
        let pem_file = format!(
            "pub fn safe_before() {{}}\n// -----BEGIN RSA PRIVATE KEY-----\n{pem_lines}\n// -----END RSA PRIVATE KEY-----\npub fn safe_after() {{}}\n"
        );
        fs::write(ws_sec.join("src/pem_holder.rs"), pem_file).unwrap();
        fs::write(
            ws_sec.join("src/keep_me.rs"),
            "pub fn stable_keep() -> i32 { 42 }\n",
        )
        .unwrap();
        fs::write(
            ws_sec.join("src/remove_me.rs"),
            "pub fn vanish_soon() -> i32 { 7 }\n",
        )
        .unwrap();
        for bad in [
            ".npmrc",
            ".netrc",
            "credentials.json",
            "prod.env",
            ".envrc",
            "service-account.json",
            "gcp-service_account_prod.json",
            "terraform.tfstate",
            "terraform.tfstate.backup",
        ] {
            fs::write(ws_sec.join(bad), format!("SECRET_FILE_MARKER_{bad}=123\n")).unwrap();
        }
        // R2-L6: Function on exact line 36 after a PEM block must keep start_line == 36.
        let line_pem_body = (0..30)
            .map(|i| format!("LINEPEMSECRET{i:02}ZZZZZZZZZZ"))
            .collect::<Vec<_>>()
            .join("\n");
        let line_test_src = format!(
            "pub fn before_pem() {{}}\n// -----BEGIN RSA PRIVATE KEY-----\n{line_pem_body}\n// -----END RSA PRIVATE KEY-----\n// pad 34\n// pad 35\npub fn target_line_36() -> i32 {{ 36 }}\n"
        );
        fs::write(ws_sec.join("src/line_numbers.rs"), line_test_src).unwrap();
        fs::write(
            ws_other.join("src/private.rs"),
            "pub fn other_bot_secret_symbol() -> i32 { 999 }\n",
        )
        .unwrap();

        let db = KgDb::open_in_memory().unwrap();
        let _ = db.index_workspace_code(&ws_sec, "sec", None).unwrap();
        let _ = db.index_workspace_code(&ws_other, "other", None).unwrap();

        // H4 assertions: zero PEM body bytes in any chunk, zero denied files in code_files.
        let pem_hits: i64 = db
            .conn
            .query_row(
                "SELECT COUNT(*) FROM code_chunks WHERE content_redacted LIKE '%PEMBODYSECRET%' OR content_redacted LIKE '%LINEPEMSECRET%'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(pem_hits, 0);
        let target_hits = db
            .search_code_chunks("sec", "target_line_36", None, 5)
            .unwrap();
        let target_hit = target_hits
            .iter()
            .find(|h| h.symbol_name == "target_line_36")
            .expect("target_line_36 chunk missing");
        assert_eq!(
            target_hit.start_line, 36,
            "redaction shifted line numbers: {target_hit:?}"
        );
        for bad in [
            ".npmrc",
            ".netrc",
            "credentials.json",
            "prod.env",
            ".envrc",
            "service-account.json",
            "gcp-service_account_prod.json",
            "terraform.tfstate",
            "terraform.tfstate.backup",
        ] {
            let cnt: i64 = db
                .conn
                .query_row(
                    "SELECT COUNT(*) FROM code_files WHERE path LIKE ?1",
                    params![format!("%{bad}")],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(cnt, 0, "denied file '{bad}' must not be indexed");
        }

        // H5 assertion: bot `sec` never sees bot `other`'s private chunk.
        let cross = db
            .search_code_chunks("sec", "other_bot_secret_symbol", None, 5)
            .unwrap();
        assert!(
            cross
                .iter()
                .all(|h| !h.snippet.contains("other_bot_secret_symbol")),
            "cross-bot code chunk leaked: {cross:?}"
        );
        let own = db
            .search_code_chunks("other", "other_bot_secret_symbol", None, 5)
            .unwrap();
        assert!(own
            .iter()
            .any(|h| h.symbol_name == "other_bot_secret_symbol"));

        // M6 assertion: unchanged file keeps exact chunk IDs; deleted file disappears from DB & FTS5.
        let keep_id_before: String = db
            .conn
            .query_row(
                "SELECT id FROM code_chunks WHERE bot_slug = 'sec' AND symbol_name = 'stable_keep'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        fs::remove_file(ws_sec.join("src/remove_me.rs")).unwrap();
        let _ = db.index_workspace_code(&ws_sec, "sec", None).unwrap();
        let keep_id_after: String = db
            .conn
            .query_row(
                "SELECT id FROM code_chunks WHERE bot_slug = 'sec' AND symbol_name = 'stable_keep'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(keep_id_before, keep_id_after);
        let removed_cnt: i64 = db
            .conn
            .query_row(
                "SELECT COUNT(*) FROM code_chunks_fts WHERE code_chunks_fts MATCH 'vanish_soon'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(removed_cnt, 0);

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn r3_m2_l3_multiline_redaction_all_formats_and_exact_end_line() {
        let base = std::env::temp_dir().join(format!(
            "jeo-bot-codeidx-r3m2-{}",
            jeo_bot_store::random_hex(6).unwrap()
        ));
        fs::create_dir_all(base.join("src")).unwrap();
        fs::write(
            base.join("src/cfg.json"),
            "{\n  \"password\":\n    \"JSON_SECRET_99\"\n}\n",
        )
        .unwrap();
        fs::write(
            base.join("src/cfg.ts"),
            "export const cfg = {\n  \"api_key\":\n    \"TS_SECRET_99\",\n};\n",
        )
        .unwrap();
        fs::write(
            base.join("src/auth.rs"),
            "pub fn f() {\n    let password =\n        \"RUST_SECRET_99\";\n}\n",
        )
        .unwrap();
        fs::write(
            base.join("src/auth.js"),
            "export function g() {\n  const password =\n    \"JS_SECRET_99\";\n}\n",
        )
        .unwrap();
        fs::write(
            base.join("src/stack.yaml"),
            "token:\n  YAML_TOK_1\npassword:\n  YAML_PASS_2\nsecret:\n  YAML_SEC_3\n",
        )
        .unwrap();
        fs::write(base.join("src/single.rs"), "pub fn single_line_fn() {}\n").unwrap();
        let pem_body = (0..30)
            .map(|i| format!("R3PEMBODY{i:02}XXXX"))
            .collect::<Vec<_>>()
            .join("\n");
        fs::write(
            base.join("src/after_pem.rs"),
            format!(
                "pub fn before_pem() {{}}\n// -----BEGIN RSA PRIVATE KEY-----\n{pem_body}\n// -----END RSA PRIVATE KEY-----\n// pad 34\n// pad 35\npub fn target_line_36() -> i32 {{ 36 }}\n"
            ),
        )
        .unwrap();

        let db = KgDb::open_in_memory().unwrap();
        let _ = db.index_workspace_code(&base, "sec", None).unwrap();

        for secret in [
            "JSON_SECRET_99",
            "TS_SECRET_99",
            "RUST_SECRET_99",
            "JS_SECRET_99",
            "YAML_TOK_1",
            "YAML_PASS_2",
            "YAML_SEC_3",
            "R3PEMBODY",
        ] {
            let cnt: i64 = db
                .conn
                .query_row(
                    "SELECT COUNT(*) FROM code_chunks WHERE content_redacted LIKE ?1",
                    params![format!("%{secret}%")],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(
                cnt, 0,
                "multi-line secret leaked into code_chunks: {secret}"
            );
        }

        let single_hits = db
            .search_code_chunks("sec", "single_line_fn", None, 5)
            .unwrap();
        let single_hit = single_hits
            .iter()
            .find(|h| h.symbol_name == "single_line_fn")
            .expect("single_line_fn missing");
        assert_eq!(single_hit.start_line, 1);
        assert_eq!(single_hit.end_line, 1);

        let target_hits = db
            .search_code_chunks("sec", "target_line_36", None, 5)
            .unwrap();
        let target_hit = target_hits
            .iter()
            .find(|h| h.symbol_name == "target_line_36")
            .expect("target_line_36 missing");
        assert_eq!(target_hit.start_line, 36);
        assert_eq!(target_hit.end_line, 36);

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn detect_definition_symbol_covers_async_and_boost_uses_token_boundaries() {
        assert_eq!(
            detect_definition_symbol("pub async fn run_worker() {}").as_deref(),
            Some("run_worker")
        );
        assert_eq!(
            detect_definition_symbol("pub(crate) async fn sync_state() {}").as_deref(),
            Some("sync_state")
        );
        assert_eq!(
            detect_definition_symbol("pub const fn max_cap() -> usize { 1 }").as_deref(),
            Some("max_cap")
        );
        assert_eq!(
            detect_definition_symbol("pub(super) fn helper() {}").as_deref(),
            Some("helper")
        );
        assert_eq!(
            detect_definition_symbol("pub type BotResult<T> = Result<T, ()>;").as_deref(),
            Some("BotResult")
        );
        assert_eq!(
            detect_definition_symbol("type LocalId = String;").as_deref(),
            Some("LocalId")
        );
        assert_eq!(
            detect_definition_symbol("export async function fetchData() {}").as_deref(),
            Some("fetchData")
        );
        assert_eq!(
            detect_definition_symbol("export default function App() {}").as_deref(),
            Some("App")
        );
        assert_eq!(
            detect_definition_symbol("export const CONFIG = {};").as_deref(),
            Some("CONFIG")
        );
        assert_eq!(
            detect_definition_symbol("async def handle_event():").as_deref(),
            Some("handle_event")
        );
        assert_eq!(
            detect_definition_symbol("impl<T: Send> QueueWorker<T> {").as_deref(),
            Some("QueueWorker")
        );

        assert!(contains_ident_token("find run_worker()", "run_worker"));
        assert!(!contains_ident_token("run_worker_helper", "run_worker"));
        assert!(!contains_ident_token("my_run_worker", "run_worker"));

        let base = std::env::temp_dir().join(format!(
            "jeo-bot-codeidx-bound-{}",
            jeo_bot_store::random_hex(6).unwrap()
        ));
        fs::create_dir_all(base.join("src")).unwrap();
        fs::write(
            base.join("src/a.rs"),
            "pub fn a() -> i32 { 1 }\npub async fn compute_token_exact() -> i32 { 2 }\n",
        )
        .unwrap();
        fs::write(
            base.join("src/b.rs"),
            "pub fn compute_token_exact_helper() -> i32 { 3 }\n",
        )
        .unwrap();
        let db = KgDb::open_in_memory().unwrap();
        let _ = db.index_workspace_code(&base, "sec", None).unwrap();
        let hits = db
            .search_code_chunks("sec", "compute_token_exact_helper", None, 5)
            .unwrap();
        assert_eq!(hits[0].symbol_name, "compute_token_exact_helper");
        let _ = fs::remove_dir_all(&base);
    }
}
