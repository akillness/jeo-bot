//! Workspace code search helper guarded by `ToolGate::check_tool(bot, "search")`.

use crate::{AgentError, ToolGate};
use jeo_bot_kg::{CodeIndexReport, CodeSearchHit, KgDb};
use jeo_bot_types::{BotConfig, EmbeddingProvider};
use std::path::Path;

pub fn index_bot_workspace_code(
    kg: &KgDb,
    bot: &BotConfig,
    embedder: Option<&dyn EmbeddingProvider>,
) -> Result<CodeIndexReport, AgentError> {
    ToolGate::default().check_tool(bot, "search")?;
    kg.index_workspace_code(Path::new(&bot.workspace), &bot.slug, embedder)
        .map_err(|e| AgentError::ToolDenied("search".to_string(), bot.slug.clone(), e.to_string()))
}

pub fn search_bot_workspace_code(
    kg: &KgDb,
    bot: &BotConfig,
    query: &str,
    embedder: Option<&dyn EmbeddingProvider>,
    top_k: usize,
) -> Result<Vec<CodeSearchHit>, AgentError> {
    ToolGate::default().check_tool(bot, "search")?;
    kg.search_code_chunks(&bot.slug, query, embedder, top_k)
        .map_err(|e| AgentError::ToolDenied("search".to_string(), bot.slug.clone(), e.to_string()))
}
