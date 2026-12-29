//! Lossless-guarded command output compressor (RTK semantics) with exact exit codes,
//! error-anchor preservation, ANSI/CR folding, recall SHA-256 markers, and `never_worse`.

use jeo_bot_policy::{
    is_compress_bypass_env_val, is_compress_bypass_flags, is_do_not_distort_command,
    looks_like_structured_or_hash_payload, sha256_hex, CompressionMode,
    OUTPUT_COMPRESS_ERROR_CONTEXT_LINES, OUTPUT_COMPRESS_HEAD_LINES, OUTPUT_COMPRESS_MIN_BYTES,
    OUTPUT_COMPRESS_TAIL_LINES,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawCommandOutput {
    pub command: String,
    pub args: Vec<String>,
    pub stdout: String,
    pub stderr: String,
    pub exit_code: Option<i32>,
    pub timed_out: bool,
    pub raw: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompressedCommandOutput {
    pub text: String,
    pub original_bytes: usize,
    pub compressed_bytes: usize,
    pub exit_code: Option<i32>,
    pub timed_out: bool,
    pub bypassed: bool,
    pub recall_sha256: Option<String>,
    pub omitted_bytes: usize,
}

#[derive(Debug, Clone)]
pub struct OutputCompressor {
    mode: CompressionMode,
    min_size: usize,
    jeo_no_compress: Option<String>,
    rtk_disabled: Option<String>,
}

impl Default for OutputCompressor {
    fn default() -> Self {
        Self::new(CompressionMode::Auto)
    }
}

impl OutputCompressor {
    pub fn new(mode: CompressionMode) -> Self {
        Self {
            mode,
            min_size: OUTPUT_COMPRESS_MIN_BYTES,
            jeo_no_compress: std::env::var("JEO_BOT_NO_COMPRESS").ok(),
            rtk_disabled: std::env::var("RTK_DISABLED").ok(),
        }
    }

    pub fn with_min_size(mut self, min_size: usize) -> Self {
        self.min_size = min_size;
        self
    }

    pub fn with_env_overrides(
        mut self,
        jeo_no_compress: Option<String>,
        rtk_disabled: Option<String>,
    ) -> Self {
        self.jeo_no_compress = jeo_no_compress;
        self.rtk_disabled = rtk_disabled;
        self
    }

    pub fn compress(&self, out: &RawCommandOutput) -> CompressedCommandOutput {
        let combined = combine_streams(&out.stdout, &out.stderr);
        let original_bytes = combined.len();
        let arg_refs: Vec<&str> = out.args.iter().map(String::as_str).collect();
        let full_cmd = if out.args.is_empty() {
            out.command.clone()
        } else {
            format!("{} {}", out.command, out.args.join(" "))
        };

        let bypass = self.mode == CompressionMode::Raw
            || out.raw
            || is_compress_bypass_flags(&arg_refs)
            || is_compress_bypass_env_val(
                self.jeo_no_compress.as_deref(),
                self.rtk_disabled.as_deref(),
            )
            || is_do_not_distort_command(&full_cmd)
            || looks_like_structured_or_hash_payload(&combined)
            || (!out.stdout.is_empty() && looks_like_structured_or_hash_payload(&out.stdout))
            || (!out.stderr.is_empty() && looks_like_structured_or_hash_payload(&out.stderr))
            || combined.len() < self.min_size;

        if bypass {
            return CompressedCommandOutput {
                text: combined,
                original_bytes,
                compressed_bytes: original_bytes,
                exit_code: out.exit_code,
                timed_out: out.timed_out,
                bypassed: true,
                recall_sha256: None,
                omitted_bytes: 0,
            };
        }

        let recall_hex = sha256_hex(combined.as_bytes());
        let lossless = fold_lossless(&combined);
        let (candidate, omitted_any) = if self.mode == CompressionMode::LosslessOnly {
            (lossless, false)
        } else if out.exit_code != Some(0) || out.timed_out {
            compress_failure(&lossless, out.exit_code, &recall_hex)
        } else {
            compress_success(&lossless, &recall_hex)
        };

        // Enforce `never_worse`: never return output as large or larger than the original.
        if candidate.len() >= original_bytes {
            return CompressedCommandOutput {
                text: combined,
                original_bytes,
                compressed_bytes: original_bytes,
                exit_code: out.exit_code,
                timed_out: out.timed_out,
                bypassed: false,
                recall_sha256: None,
                omitted_bytes: 0,
            };
        }

        let compressed_bytes = candidate.len();
        CompressedCommandOutput {
            text: candidate,
            original_bytes,
            compressed_bytes,
            exit_code: out.exit_code,
            timed_out: out.timed_out,
            bypassed: false,
            recall_sha256: omitted_any.then_some(recall_hex),
            omitted_bytes: original_bytes.saturating_sub(compressed_bytes),
        }
    }
}

fn combine_streams(stdout: &str, stderr: &str) -> String {
    if stderr.is_empty() {
        stdout.to_string()
    } else if stdout.is_empty() {
        stderr.to_string()
    } else if stdout.ends_with('\n') {
        format!("{stdout}{stderr}")
    } else {
        format!("{stdout}\n{stderr}")
    }
}

fn is_error_anchor(line: &str) -> bool {
    const ANCHORS: &[&str] = &[
        "error[",
        "error:",
        "error TS",
        "Error:",
        "ERROR:",
        "fatal:",
        "FATAL:",
        "warning[",
        "--> ",
        "panicked at",
        "FAILED",
        "Traceback",
        "AssertionError",
        "note:",
        "help:",
    ];
    line.starts_with("E   ") || ANCHORS.iter().any(|anchor| line.contains(anchor))
}

fn compress_failure(input: &str, exit_code: Option<i32>, recall_hex: &str) -> (String, bool) {
    let lines: Vec<&str> = input.split('\n').collect();
    let len = lines.len();
    if len == 0 {
        return (String::new(), false);
    }

    let mut keep = vec![false; len];
    for flag in keep.iter_mut().take(OUTPUT_COMPRESS_HEAD_LINES.min(len)) {
        *flag = true;
    }
    let tail_start = len.saturating_sub(OUTPUT_COMPRESS_TAIL_LINES);
    for flag in keep.iter_mut().skip(tail_start) {
        *flag = true;
    }
    for (idx, line) in lines.iter().enumerate() {
        if is_error_anchor(line) {
            let start = idx.saturating_sub(OUTPUT_COMPRESS_ERROR_CONTEXT_LINES);
            let end = (idx + OUTPUT_COMPRESS_ERROR_CONTEXT_LINES).min(len - 1);
            for flag in keep.iter_mut().take(end + 1).skip(start) {
                *flag = true;
            }
        }
    }

    let exit_label = exit_code.map_or_else(|| "none".to_string(), |c| c.to_string());
    let mut out = Vec::new();
    let mut omitted_any = false;
    let mut idx = 0usize;
    while idx < len {
        if keep[idx] {
            out.push(lines[idx].to_string());
            idx += 1;
        } else {
            let start = idx;
            while idx < len && !keep[idx] {
                idx += 1;
            }
            let omitted = idx - start;
            omitted_any = true;
            out.push(format!(
                "[rtk: exit={exit_label}, omitted={omitted}, recall_sha256={recall_hex}]"
            ));
        }
    }

    (out.join("\n"), omitted_any)
}

fn compress_success(input: &str, recall_hex: &str) -> (String, bool) {
    let raw_lines: Vec<&str> = input.split('\n').collect();
    let mut deduped = Vec::with_capacity(raw_lines.len());
    let mut omitted_any = false;

    let mut idx = 0usize;
    while idx < raw_lines.len() {
        let line = raw_lines[idx];
        let mut run = 1usize;
        while idx + run < raw_lines.len() && raw_lines[idx + run] == line {
            run += 1;
        }
        deduped.push(line.to_string());
        if run > 1 {
            let marker = format!("[... repeated {} times]", run - 1);
            let repeated_bytes = (run - 1) * (line.len() + 1);
            if marker.len() + 1 < repeated_bytes {
                deduped.push(marker);
                omitted_any = true;
            } else {
                for _ in 1..run {
                    deduped.push(line.to_string());
                }
            }
        }
        idx += run;
    }

    if deduped.len() <= OUTPUT_COMPRESS_HEAD_LINES + OUTPUT_COMPRESS_TAIL_LINES + 1 {
        return (deduped.join("\n"), omitted_any);
    }

    let len = deduped.len();
    let tail_start = len.saturating_sub(OUTPUT_COMPRESS_TAIL_LINES);
    let omitted = tail_start.saturating_sub(OUTPUT_COMPRESS_HEAD_LINES);
    if omitted == 0 {
        return (deduped.join("\n"), omitted_any);
    }

    let mut out = Vec::with_capacity(OUTPUT_COMPRESS_HEAD_LINES + OUTPUT_COMPRESS_TAIL_LINES + 1);
    out.extend_from_slice(&deduped[..OUTPUT_COMPRESS_HEAD_LINES]);
    out.push(format!(
        "[rtk: exit=0, omitted={omitted}, recall_sha256={recall_hex}]"
    ));
    out.extend_from_slice(&deduped[tail_start..]);
    (out.join("\n"), true)
}

fn fold_lossless(input: &str) -> String {
    let stripped = strip_ansi_sequences(input);
    stripped
        .split('\n')
        .map(fold_cr_overwrites)
        .collect::<Vec<_>>()
        .join("\n")
}

fn fold_cr_overwrites(line: &str) -> &str {
    let trimmed = line.strip_suffix('\r').unwrap_or(line);
    if !trimmed.contains('\r') {
        return trimmed;
    }
    trimmed
        .rsplit('\r')
        .find(|seg| !seg.is_empty())
        .unwrap_or("")
}

fn strip_ansi_sequences(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] != 0x1b {
            if let Some(ch) = input[i..].chars().next() {
                out.push(ch);
                i += ch.len_utf8();
            } else {
                break;
            }
            continue;
        }
        match bytes.get(i + 1).copied() {
            Some(b'[') => {
                // Only strip a CSI sequence when cleanly terminated within 64 bytes.
                let limit = (i + 2 + 64).min(bytes.len());
                let mut j = i + 2;
                while j < limit && (0x20..=0x3F).contains(&bytes[j]) {
                    j += 1;
                }
                if j < limit && (0x40..=0x7E).contains(&bytes[j]) {
                    i = j + 1;
                    continue;
                }
                out.push('\x1b');
                i += 1;
            }
            Some(b']') => {
                // Only strip an OSC sequence when terminated by BEL (\x07) or ST (\x1b\\)
                // on the same line within 256 bytes; never swallow subsequent payload.
                let limit = (i + 2 + 256).min(bytes.len());
                let mut j = i + 2;
                let mut consumed_end = None;
                while j < limit {
                    let b = bytes[j];
                    if b == b'\n' || b == b'\r' {
                        break;
                    }
                    if b == 0x07 {
                        consumed_end = Some(j + 1);
                        break;
                    }
                    if b == 0x1b && j + 1 < bytes.len() && bytes[j + 1] == b'\\' {
                        consumed_end = Some(j + 2);
                        break;
                    }
                    j += 1;
                }
                if let Some(end) = consumed_end {
                    i = end;
                    continue;
                }
                out.push('\x1b');
                i += 1;
            }
            _ => {
                out.push('\x1b');
                i += 1;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn compressor() -> OutputCompressor {
        OutputCompressor::new(CompressionMode::Auto).with_env_overrides(None, None)
    }

    #[test]
    fn rtk_preserves_exit_code_json_hashes_and_rustc_errors() {
        let comp = compressor();

        // 1. Failure (exit 101) preserves rustc error + location + +/-3 context lines + recall SHA.
        let mut lines = Vec::new();
        for i in 0..200 {
            lines.push(format!(
                "   Compiling crate-{i} v0.1.0 (/workspace/crate-{i})"
            ));
        }
        lines[97] = "context-before-3".to_string();
        lines[98] = "context-before-2".to_string();
        lines[99] = "context-before-1".to_string();
        lines[100] = "error[E0308]: mismatched types".to_string();
        lines[101] = "  --> src/lib.rs:42:9".to_string();
        lines[102] = "context-after-1".to_string();
        lines[103] = "context-after-2".to_string();
        lines[104] = "context-after-3".to_string();
        let raw_err = RawCommandOutput {
            command: "cargo".into(),
            args: vec!["build".into()],
            stdout: String::new(),
            stderr: lines.join("\n"),
            exit_code: Some(101),
            timed_out: false,
            raw: false,
        };
        let out_err = comp.compress(&raw_err);
        assert_eq!(out_err.exit_code, Some(101));
        assert!(!out_err.bypassed);
        assert!(out_err.compressed_bytes < out_err.original_bytes);
        assert!(out_err.text.contains("error[E0308]: mismatched types"));
        assert!(out_err.text.contains("--> src/lib.rs:42:9"));
        assert!(out_err.text.contains("context-before-3"));
        assert!(out_err.text.contains("context-after-3"));
        assert!(out_err.text.contains("[rtk: exit=101, omitted="));
        assert_eq!(
            out_err.recall_sha256.as_deref(),
            Some(sha256_hex(raw_err.stderr.as_bytes()).as_str())
        );

        // 2. 100 KiB JSON payload is strictly lossless (bypassed).
        let big_json = format!(
            r#"{{"items":[{}]}}"#,
            (0..5000)
                .map(|i| format!(r#"{{"id":{i},"v":"payload-value-0123456789"}}"#))
                .collect::<Vec<_>>()
                .join(",")
        );
        assert!(big_json.len() >= 100 * 1024);
        let out_json = comp.compress(&RawCommandOutput {
            command: "cat".into(),
            args: vec!["data.json".into()],
            stdout: big_json.clone(),
            stderr: String::new(),
            exit_code: Some(0),
            timed_out: false,
            raw: false,
        });
        assert!(out_json.bypassed);
        assert_eq!(out_json.text, big_json);

        // 3. SHA-256 digest lines are lossless.
        let hashes = (0..20)
            .map(|i| format!("{}  file-{i}.bin", sha256_hex(format!("f-{i}").as_bytes())))
            .collect::<Vec<_>>()
            .join("\n");
        let out_hash = comp.compress(&RawCommandOutput {
            command: "checksums".into(),
            args: vec![],
            stdout: hashes.clone(),
            stderr: String::new(),
            exit_code: Some(0),
            timed_out: false,
            raw: false,
        });
        assert!(out_hash.bypassed);
        assert_eq!(out_hash.text, hashes);

        // 4. Unified git diff is lossless.
        let diff = format!(
            "diff --git a/src/lib.rs b/src/lib.rs\n@@ -1,5 +1,5 @@\n{}",
            (0..80)
                .map(|i| format!("+line-{i} added for unified diff preservation test"))
                .collect::<Vec<_>>()
                .join("\n")
        );
        let out_diff = comp.compress(&RawCommandOutput {
            command: "git".into(),
            args: vec!["diff".into()],
            stdout: diff.clone(),
            stderr: String::new(),
            exit_code: Some(0),
            timed_out: false,
            raw: false,
        });
        assert!(out_diff.bypassed);
        assert_eq!(out_diff.text, diff);

        // 5. `--raw` flag and env bypasses pass through untouched.
        let noisy = (0..100)
            .map(|_| "repeated noisy build line 0123456789")
            .collect::<Vec<_>>()
            .join("\n");
        let out_raw = comp.compress(&RawCommandOutput {
            command: "cargo".into(),
            args: vec!["check".into(), "--raw".into()],
            stdout: noisy.clone(),
            stderr: String::new(),
            exit_code: Some(0),
            timed_out: false,
            raw: false,
        });
        assert!(out_raw.bypassed);
        assert_eq!(out_raw.text, noisy);

        let env_bypass =
            OutputCompressor::new(CompressionMode::Auto).with_env_overrides(Some("1".into()), None);
        let out_env = env_bypass.compress(&RawCommandOutput {
            command: "cargo".into(),
            args: vec!["check".into()],
            stdout: noisy.clone(),
            stderr: String::new(),
            exit_code: Some(0),
            timed_out: false,
            raw: false,
        });
        assert!(out_env.bypassed);
        assert_eq!(out_env.text, noisy);

        // 6. Success folding strips ANSI, folds CR progress, deduplicates repeats.
        let progress = format!(
            "\x1b[32mprogress 10%\rprogress 50%\rprogress 100%\x1b[0m\n{}",
            (0..60)
                .map(|_| "ok test_item_repeated_line_0123456789")
                .collect::<Vec<_>>()
                .join("\n")
        );
        let out_ok = comp.compress(&RawCommandOutput {
            command: "cargo".into(),
            args: vec!["test".into()],
            stdout: progress,
            stderr: String::new(),
            exit_code: Some(0),
            timed_out: false,
            raw: false,
        });
        assert!(!out_ok.bypassed);
        assert!(out_ok.text.contains("progress 100%"));
        assert!(!out_ok.text.contains("progress 10%"));
        assert!(!out_ok.text.contains("\x1b["));
        assert!(out_ok.text.contains("[... repeated 59 times]"));
        assert!(out_ok.compressed_bytes < out_ok.original_bytes);

        // 7. `never_worse`: output that cannot shrink returns original untouched.
        let unshrinkable = (0..61)
            .map(|i| format!("unique-line-{i}"))
            .collect::<Vec<_>>()
            .join("\n");
        let out_nw = comp.compress(&RawCommandOutput {
            command: "echo".into(),
            args: vec!["lines".into()],
            stdout: unshrinkable.clone(),
            stderr: String::new(),
            exit_code: Some(0),
            timed_out: false,
            raw: false,
        });
        assert!(!out_nw.bypassed);
        assert_eq!(out_nw.text, unshrinkable);
        assert_eq!(out_nw.omitted_bytes, 0);
        assert_eq!(out_nw.recall_sha256, None);
    }

    #[test]
    fn m9_preserves_generic_error_fatal_lines_and_unterminated_osc_in_lossless() {
        let comp = compressor();
        let mut lines = Vec::new();
        for i in 0..160 {
            lines.push(format!("step-{i} building object file {i}.o ok"));
        }
        lines[70] = "main.c:10:5: error: undeclared identifier".to_string();
        lines[100] = "Error: Cannot find module './missing'".to_string();
        lines[130] = "fatal: not a git repository".to_string();

        let out = comp.compress(&RawCommandOutput {
            command: "build".into(),
            args: vec![],
            stdout: lines.join("\n"),
            stderr: String::new(),
            exit_code: Some(1),
            timed_out: false,
            raw: false,
        });
        assert!(out.text.contains("main.c:10:5: error:"));
        assert!(out.text.contains("Error: Cannot find module './missing'"));
        assert!(out.text.contains("fatal: not a git repository"));
        assert!(out.compressed_bytes < out.original_bytes);

        let lossless =
            OutputCompressor::new(CompressionMode::LosslessOnly).with_env_overrides(None, None);
        let unterminated = format!(
            "\x1b]0;window-title-without-bel\nimportant payload kept intact {}",
            "x".repeat(600)
        );
        let lout = lossless.compress(&RawCommandOutput {
            command: "cat".into(),
            args: vec![],
            stdout: unterminated,
            stderr: String::new(),
            exit_code: Some(0),
            timed_out: false,
            raw: false,
        });
        assert!(lout.text.contains("important payload kept intact"));
    }

    #[test]
    fn l8_preserves_typescript_ts_errors_and_pytest_assert_lines() {
        let comp = compressor();
        let mut lines = Vec::new();
        for i in 0..160 {
            lines.push(format!("step-{i} compiling module-{i} ok"));
        }
        lines[60] = "src/app.ts(12,5): error TS2304: Cannot find name 'x'.".to_string();
        lines[95] = "E   assert 1 == 2".to_string();
        lines[125] = "E       AssertionError: mismatch".to_string();

        let out = comp.compress(&RawCommandOutput {
            command: "test".into(),
            args: vec![],
            stdout: lines.join("\n"),
            stderr: String::new(),
            exit_code: Some(1),
            timed_out: false,
            raw: false,
        });
        assert!(out
            .text
            .contains("src/app.ts(12,5): error TS2304: Cannot find name 'x'."));
        assert!(out.text.contains("E   assert 1 == 2"));
        assert!(out.text.contains("E       AssertionError: mismatch"));
        assert!(out.compressed_bytes < out.original_bytes);
    }

    #[test]
    fn rtk_failure_preserves_ansi_colored_rustc_and_tsc_error_anchors() {
        let comp = compressor();
        let mut lines = Vec::new();
        for i in 0..180 {
            lines.push(format!("   Compiling dep-{i} v0.1.0 (/ws/dep-{i})"));
        }
        lines[60] = "\x1b[1;31merror\x1b[0m[E0308]: mismatched types".to_string();
        lines[61] = "  \x1b[1;34m--> \x1b[0msrc/main.rs:14:5".to_string();
        lines[95] = "src/ui.ts(8,3): \x1b[31merror\x1b[0m TS2322: Type 'string' is not assignable"
            .to_string();
        lines[130] = "test auth::login ... \x1b[31mFAILED\x1b[0m".to_string();
        let raw_stderr = lines.join("\n");
        let out = comp.compress(&RawCommandOutput {
            command: "cargo".into(),
            args: vec!["test".into()],
            stdout: String::new(),
            stderr: raw_stderr.clone(),
            exit_code: Some(101),
            timed_out: false,
            raw: false,
        });
        assert_eq!(out.exit_code, Some(101));
        assert!(!out.bypassed);
        assert!(out.text.contains("error[E0308]: mismatched types"));
        assert!(out.text.contains("--> src/main.rs:14:5"));
        assert!(out
            .text
            .contains("error TS2322: Type 'string' is not assignable"));
        assert!(out.text.contains("test auth::login ... FAILED"));
        assert!(!out.text.contains("\x1b["));
        assert_eq!(
            out.recall_sha256.as_deref(),
            Some(sha256_hex(raw_stderr.as_bytes()).as_str())
        );
    }
}
