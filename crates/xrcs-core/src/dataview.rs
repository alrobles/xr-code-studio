//! Paginated `DataFrame` explorer (`<= 500` rows/page) and `View(df)` REPL
//! interception for `xr-code-studio`.

use xr_worker::{DataFramePage, RWorkerSession};

/// Extracts `binding` if `input` is a `View(binding)` or `utils::View(binding)` call.
#[must_use]
pub fn parse_view_call(input: &str) -> Option<String> {
    let trimmed = input.trim();
    let rest = trimmed
        .strip_prefix("View(")
        .or_else(|| trimmed.strip_prefix("utils::View("))?;
    let inner = rest.strip_suffix(')')?.trim();
    let ident = inner.trim_matches(|c| c == '"' || c == '\'' || c == '`');
    if ident.is_empty()
        || !ident
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_')
    {
        return None;
    }
    Some(ident.to_string())
}

/// Fetches a paginated slice (`<= 500` rows) from the persistent `xr-worker`.
pub fn slice_worker_dataframe(
    worker: &mut RWorkerSession,
    binding: &str,
    offset: usize,
    limit: usize,
) -> anyhow::Result<DataFramePage> {
    worker.slice_dataframe(binding, offset, limit.clamp(1, 500), false)
}
