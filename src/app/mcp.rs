//! Model Context Protocol server: `bibtui mcp <file.bib>`.
//!
//! Speaks MCP (JSON-RPC 2.0, one message per line) over stdin/stdout so an
//! AI assistant can search, read, edit, import into and save a library.
//! Every operation goes through the same [`App`] the TUI uses, so edits get
//! the same citation-key templates, undo, save actions, sorting, attachment
//! renaming and external-change protection as interactive edits.
//!
//! Changes stay in memory until the `save` tool is called. While there are
//! no unsaved changes, the library is reloaded whenever the file changes on
//! disk (for example after a save in a running TUI).

use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::path::PathBuf;

use anyhow::{Context, Result};
use indexmap::IndexMap;
use serde_json::{json, Map, Value};

use super::actions::UndoItem;
use super::groups::find_group_node;
use super::App;
use crate::bib::citekey::generate_citekey;
use crate::bib::dedup::find_matches_for;
use crate::bib::model::{Entry, EntryType, GroupNode, GroupType, RawItem};
use crate::bib::parser::{build_database, parse_bib_file};
use crate::bib::validate::{field_name_error, value_syntax_error};
use crate::bib::writer::serialize_entry;
use crate::config::schema::Config;
use crate::search::engine::SearchEngine;
use crate::search::filter::filter_by_group;
use crate::util::citation::format_citation_with;

/// Protocol revisions this server can speak, newest first.
const PROTOCOL_VERSIONS: &[&str] = &["2025-06-18", "2025-03-26", "2024-11-05"];

const INSTRUCTIONS: &str = "Tools for a BibTeX library managed by bibtui. \
Edits (add_entry, update_entry, rename_key, delete_entry, set_groups, \
import_entry, undo) change the library in memory only; call save to write \
the .bib file. Search uses bibtui's fuzzy matcher: space-separated terms all \
must match, and field:term restricts a term to one field (e.g. \
`author:kulesza year:2019 transport`).";

/// Result of one tool call: text for the assistant, or an error message.
type ToolResult = std::result::Result<String, String>;

/// An MCP server bound to one library.
pub struct McpServer {
    app: App,
    /// The YAML configuration layer, reused when the library is reloaded.
    config: Config,
}

impl McpServer {
    pub fn new(bib_path: PathBuf, config: Config) -> Result<Self> {
        let app = App::new(bib_path, config.clone())?;
        Ok(McpServer { app, config })
    }

    /// Serve requests from `input` until it closes, writing responses to `output`.
    pub fn serve<R: BufRead, W: Write>(&mut self, input: R, mut output: W) -> Result<()> {
        for line in input.lines() {
            let line = line.context("reading MCP request")?;
            if line.trim().is_empty() {
                continue;
            }
            let response = match serde_json::from_str::<Value>(&line) {
                Ok(Value::Array(batch)) => {
                    let replies: Vec<Value> = batch
                        .iter()
                        .filter_map(|m| self.handle_message(m))
                        .collect();
                    (!replies.is_empty()).then_some(Value::Array(replies))
                }
                Ok(message) => self.handle_message(&message),
                Err(e) => Some(error_response(
                    Value::Null,
                    -32700,
                    &format!("Parse error: {e}"),
                )),
            };
            if let Some(response) = response {
                writeln!(output, "{response}")?;
                output.flush()?;
            }
        }
        Ok(())
    }

    /// Handle one JSON-RPC message; `None` for notifications.
    pub fn handle_message(&mut self, message: &Value) -> Option<Value> {
        let method = message.get("method").and_then(Value::as_str);
        let id = message.get("id").cloned();
        let Some(method) = method else {
            // A response to a request we never send, or garbage.
            return id.map(|id| error_response(id, -32600, "Invalid request"));
        };
        let id = id?; // notifications (initialized, cancelled, ...) need no reply
        let params = message.get("params").cloned().unwrap_or(Value::Null);
        let result = match method {
            "initialize" => Ok(self.initialize(&params)),
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({ "tools": tool_definitions() })),
            "tools/call" => self.call_tool(&params),
            "resources/list" => Ok(json!({ "resources": [] })),
            "prompts/list" => Ok(json!({ "prompts": [] })),
            other => Err((-32601, format!("Method not found: {other}"))),
        };
        Some(match result {
            Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
            Err((code, message)) => error_response(id, code, &message),
        })
    }

    fn initialize(&self, params: &Value) -> Value {
        let requested = params.get("protocolVersion").and_then(Value::as_str);
        let version = requested
            .filter(|v| PROTOCOL_VERSIONS.contains(v))
            .unwrap_or(PROTOCOL_VERSIONS[0]);
        json!({
            "protocolVersion": version,
            "capabilities": { "tools": {} },
            "serverInfo": { "name": "bibtui", "version": env!("CARGO_PKG_VERSION") },
            "instructions": INSTRUCTIONS,
        })
    }

    fn call_tool(&mut self, params: &Value) -> std::result::Result<Value, (i64, String)> {
        let name = params
            .get("name")
            .and_then(Value::as_str)
            .ok_or((-32602, "tools/call needs a tool name".to_string()))?;
        let empty = Map::new();
        let args = params
            .get("arguments")
            .and_then(Value::as_object)
            .unwrap_or(&empty);
        if !tool_definitions()
            .iter()
            .any(|t| t["name"].as_str() == Some(name))
        {
            return Err((-32602, format!("Unknown tool: {name}")));
        }
        let reloaded = self.reload_if_changed_on_disk();
        let result = match reloaded {
            Err(e) => Err(format!("Could not reload the library: {e:#}")),
            Ok(reloaded) => self.dispatch(name, args).map(|text| {
                if reloaded {
                    format!("(Library reloaded: the file changed on disk.)\n{text}")
                } else {
                    text
                }
            }),
        };
        Ok(match result {
            Ok(text) => json!({ "content": [{ "type": "text", "text": text }] }),
            Err(text) => json!({ "content": [{ "type": "text", "text": text }], "isError": true }),
        })
    }

    fn dispatch(&mut self, name: &str, args: &Map<String, Value>) -> ToolResult {
        match name {
            "library_info" => self.library_info(),
            "search_entries" => self.search_entries(args),
            "get_entry" => self.get_entry(args),
            "list_groups" => self.list_groups(),
            "format_citation" => self.format_citations(args),
            "find_duplicates" => self.find_duplicates(args),
            "check_save_actions" => self.check_save_actions(args),
            "export" => self.export(args),
            "add_entry" => self.add_entry(args),
            "update_entry" => self.update_entry(args),
            "rename_key" => self.rename_key(args),
            "delete_entry" => self.delete_entry(args),
            "set_groups" => self.set_groups(args),
            "import_entry" => self.import_entry(args),
            "undo" => self.undo(),
            "save" => self.save(args),
            other => Err(format!("Unknown tool: {other}")),
        }
    }

    /// With no unsaved changes, pick up a file that changed on disk.
    fn reload_if_changed_on_disk(&mut self) -> Result<bool> {
        if self.app.dirty {
            return Ok(false);
        }
        let on_disk = std::fs::read(&self.app.bib_path).ok();
        if on_disk == self.app.saved_contents {
            return Ok(false);
        }
        self.app = App::new(self.app.bib_path.clone(), self.config.clone())?;
        Ok(true)
    }

    // ── Read-only tools ─────────────────────────────────────────────────

    fn library_info(&self) -> ToolResult {
        let db = &self.app.database;
        let mut types: IndexMap<String, usize> = IndexMap::new();
        for entry in db.entries.values() {
            *types
                .entry(entry.entry_type.display_name().to_string())
                .or_default() += 1;
        }
        types.sort_by(|_, a, _, b| b.cmp(a));
        let mut groups = Vec::new();
        collect_names(&db.groups.root, &mut groups);
        let dirty: Vec<&String> = db
            .entries
            .iter()
            .filter(|(_, e)| e.dirty)
            .map(|(k, _)| k)
            .collect();
        let warnings: Vec<String> = db
            .raw_file
            .warnings
            .iter()
            .chain(&db.value_warnings)
            .map(|w| format!("line {}: {}", w.line, w.message))
            .collect();
        pretty(&json!({
            "path": self.app.bib_path.display().to_string(),
            "entries": db.entries.len(),
            "entry_types": types,
            "groups": groups.len(),
            "unsaved_changes": self.app.dirty,
            "modified_entries": dirty,
            "duplicate_keys_in_file": db.duplicate_keys,
            "citation_style": self.app.config.citation.style,
            "warnings": warnings,
        }))
    }

    fn search_entries(&mut self, args: &Map<String, Value>) -> ToolResult {
        let query = opt_str(args, "query").unwrap_or_default();
        let limit = opt_usize(args, "limit").unwrap_or(25);
        let offset = opt_usize(args, "offset").unwrap_or(0);
        let keys = self.app.sorted_keys.clone();
        let entries: Vec<&Entry> = keys
            .iter()
            .filter_map(|k| self.app.database.entries.get(k))
            .collect();
        let mut hits: Vec<usize> = SearchEngine::new()
            .search(&entries, query.trim())
            .into_iter()
            .map(|(i, _)| i)
            .collect();
        if let Some(group) = opt_str(args, "group") {
            let node = find_group_node(&self.app.database.groups.root, &group)
                .ok_or_else(|| format!("No group named '{group}' (see list_groups)"))?;
            let members: std::collections::HashSet<usize> =
                filter_by_group(&entries, node).into_iter().collect();
            hits.retain(|i| members.contains(i));
        }
        let total = hits.len();
        let page: Vec<Value> = hits
            .into_iter()
            .skip(offset)
            .take(limit)
            .map(|i| summary(entries[i]))
            .collect();
        pretty(&json!({
            "total_matches": total,
            "returned": page.len(),
            "offset": offset,
            "entries": page,
        }))
    }

    fn get_entry(&self, args: &Map<String, Value>) -> ToolResult {
        let keys = key_list(args)?;
        let mut out = Vec::new();
        for key in &keys {
            let entry = self.entry(key)?;
            out.push(json!({
                "key": entry.citation_key,
                "type": entry.entry_type.display_name(),
                "fields": entry.fields,
                "groups": entry.group_memberships,
                "unsaved_changes": entry.dirty,
                "bibtex": self.entry_bibtex(entry),
            }));
        }
        pretty(&if out.len() == 1 {
            out.remove(0)
        } else {
            Value::Array(out)
        })
    }

    fn list_groups(&self) -> ToolResult {
        let sorted: Vec<&Entry> = self
            .app
            .sorted_keys
            .iter()
            .filter_map(|k| self.app.database.entries.get(k))
            .collect();
        fn node_json(node: &GroupNode, entries: &[&Entry]) -> Value {
            let kind = match &node.group.group_type {
                GroupType::AllEntries => json!("all"),
                GroupType::Static => json!("static"),
                GroupType::Keyword {
                    field, search_term, ..
                } => json!({ "keyword": { "field": field, "term": search_term } }),
            };
            json!({
                "name": node.group.name,
                "type": kind,
                "entries": filter_by_group(entries, node).len(),
                "children": node.children.iter().map(|c| node_json(c, entries)).collect::<Vec<_>>(),
            })
        }
        pretty(&node_json(&self.app.database.groups.root, &sorted))
    }

    fn format_citations(&self, args: &Map<String, Value>) -> ToolResult {
        let keys = key_list(args)?;
        let style =
            opt_str(args, "style").unwrap_or_else(|| self.app.config.citation.style.clone());
        let mut lines = Vec::new();
        for key in &keys {
            let entry = self.entry(key)?;
            lines.push(format_citation_with(
                entry,
                &style,
                &self.app.config.save.journal_abbreviations,
            ));
        }
        Ok(lines.join("\n\n"))
    }

    fn find_duplicates(&mut self, args: &Map<String, Value>) -> ToolResult {
        if let Some(key) = opt_str(args, "key") {
            self.entry(&key)?;
            let matches = self.duplicate_matches(&key);
            if matches.is_empty() {
                return Ok(format!("No likely duplicates of '{key}'."));
            }
            return pretty(&json!(matches));
        }
        let clusters = self.app.duplicate_clusters();
        if clusters.is_empty() {
            return Ok("No duplicate clusters found.".into());
        }
        let out: Vec<Value> = clusters
            .iter()
            .map(|c| {
                json!({
                    "keys": c.keys,
                    "reasons": c.pairs.iter().map(|p| p.reason.describe()).collect::<Vec<_>>(),
                })
            })
            .collect();
        pretty(&json!(out))
    }

    fn check_save_actions(&self, args: &Map<String, Value>) -> ToolResult {
        let limit = opt_usize(args, "limit").unwrap_or(100);
        let violations = self.app.compute_violations();
        if violations.is_empty() {
            return Ok("No changes: every entry already satisfies the save actions.".into());
        }
        let shown: Vec<Value> = violations
            .iter()
            .take(limit)
            .map(|v| {
                json!({
                    "key": v.entry_key,
                    "field": v.field,
                    "action": v.action_name,
                    "old": v.old_value,
                    "new": v.new_value,
                })
            })
            .collect();
        pretty(&json!({ "total": violations.len(), "changes": shown }))
    }

    fn export(&self, args: &Map<String, Value>) -> ToolResult {
        let format = opt_str(args, "format").unwrap_or_else(|| "bibtex".into());
        let keys = match args.get("keys") {
            Some(_) => key_list(args)?,
            None => self.app.sorted_keys.clone(),
        };
        for key in &keys {
            self.entry(key)?;
        }
        match format.to_lowercase().replace(['-', '_'], "").as_str() {
            "bibtex" | "bib" => Ok(keys
                .iter()
                .filter_map(|k| self.app.database.entries.get(k))
                .map(|e| self.entry_bibtex(e))
                .collect::<Vec<_>>()
                .join("\n")),
            "csljson" | "csl" | "json" => {
                crate::util::export::export_csl_json(&self.subset(&keys)).map_err(|e| e.to_string())
            }
            "ris" => Ok(crate::util::export::export_ris(&self.subset(&keys))),
            other => Err(format!(
                "Unknown export format '{other}': use bibtex, csl-json or ris"
            )),
        }
    }

    // ── Editing tools ───────────────────────────────────────────────────

    fn add_entry(&mut self, args: &Map<String, Value>) -> ToolResult {
        let keep_keys = opt_bool(args, "keep_key").unwrap_or(false);
        let new_entries: Vec<Entry> = if let Some(text) = opt_str(args, "bibtex") {
            let raw = parse_bib_file(&text).map_err(|e| format!("Invalid BibTeX: {e:#}"))?;
            if let Some(w) = raw.warnings.first() {
                return Err(format!("Invalid BibTeX at line {}: {}", w.line, w.message));
            }
            let parsed = build_database(raw);
            if parsed.entries.is_empty() {
                return Err("The BibTeX text contains no entries".into());
            }
            parsed.entries.into_values().collect()
        } else {
            let type_name = opt_str(args, "entry_type")
                .ok_or("Give either `bibtex` text or `entry_type` with `fields`")?;
            let fields = string_map(args, "fields")?;
            let mut entry = Entry {
                entry_type: EntryType::parse(&type_name),
                citation_key: opt_str(args, "key").unwrap_or_default(),
                fields: IndexMap::new(),
                group_memberships: Vec::new(),
                raw_index: usize::MAX,
                dirty: true,
            };
            for (name, value) in fields {
                let name = checked_field(&name, &value)?;
                if !value.is_empty() {
                    entry.fields.insert(name, value);
                }
            }
            entry.group_memberships = memberships(&entry);
            vec![entry]
        };

        let explicit_key = opt_str(args, "key").is_some();
        let mut report = Vec::new();
        for mut entry in new_entries {
            for (name, value) in &entry.fields {
                checked_field(name, value)?;
            }
            let wanted = if (keep_keys || explicit_key) && !entry.citation_key.trim().is_empty() {
                entry.citation_key.trim().to_string()
            } else {
                self.template_key(&entry)
            };
            check_key(&wanted)?;
            let key = self.app.unique_citekey(&wanted, "");
            entry.citation_key = key.clone();
            entry.raw_index = usize::MAX;
            entry.dirty = true;
            self.app.database.entries.insert(key.clone(), entry);
            self.app.push_undo(UndoItem::EntryAdded {
                entry_key: key.clone(),
            });
            let duplicates = self.duplicate_matches(&key);
            report.push(json!({ "key": key, "possible_duplicates": duplicates }));
        }
        self.app.refresh_view();
        self.app.dirty = true;
        Ok(format!(
            "Added {} entr{} (unsaved):\n{}",
            report.len(),
            if report.len() == 1 { "y" } else { "ies" },
            pretty(&json!(report))?
        ))
    }

    fn update_entry(&mut self, args: &Map<String, Value>) -> ToolResult {
        let key = req_str(args, "key")?;
        self.entry(&key)?;
        let set = string_map(args, "set")?;
        let remove: Vec<String> = match args.get("remove") {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::Array(items)) => items
                .iter()
                .map(|v| v.as_str().map(|s| s.trim().to_lowercase()))
                .collect::<Option<_>>()
                .ok_or("`remove` must be a list of field names")?,
            Some(_) => return Err("`remove` must be a list of field names".into()),
        };
        let new_type = opt_str(args, "entry_type").map(|t| EntryType::parse(&t));

        let mut changes: Vec<(String, Option<String>)> = Vec::new();
        for (name, value) in set {
            let name = checked_field(&name, &value)?;
            changes.push((name, (!value.is_empty()).then_some(value)));
        }
        changes.extend(remove.into_iter().map(|name| (name, None)));

        let mut undo = Vec::new();
        let mut changed = Vec::new();
        let entry = self
            .app
            .database
            .entries
            .get_mut(&key)
            .ok_or_else(|| format!("No entry with key '{key}'"))?;
        if let Some(new_type) = new_type.filter(|t| *t != entry.entry_type) {
            undo.push(UndoItem::EntryTypeChanged {
                entry_key: key.clone(),
                old_type: entry.entry_type.clone(),
            });
            changed.push(format!("type → {}", new_type.display_name()));
            entry.entry_type = new_type;
        }
        for (name, value) in changes {
            let old = entry.fields.get(&name).cloned();
            if old == value {
                continue;
            }
            undo.push(UndoItem::FieldChanged {
                entry_key: key.clone(),
                field_name: name.clone(),
                old_value: old,
            });
            match value {
                Some(v) => {
                    entry.fields.insert(name.clone(), v);
                    changed.push(format!("set {name}"));
                }
                None => {
                    entry.fields.shift_remove(&name);
                    changed.push(format!("removed {name}"));
                }
            }
        }
        if undo.is_empty() {
            return Ok(format!("No changes to '{key}'."));
        }
        entry.dirty = true;
        entry.group_memberships = memberships(entry);
        self.app.push_undo(UndoItem::Batch(undo));
        self.app.recheck_dirty(&key);
        self.app.dirty = true;
        self.app.refresh_view();

        let mut message = format!("Updated '{key}' (unsaved): {}.", changed.join(", "));
        if opt_bool(args, "regenerate_key").unwrap_or(false) {
            let new_key = self.rename(&key, None)?;
            message.push_str(&format!(" Citation key is now '{new_key}'."));
        }
        Ok(message)
    }

    fn rename_key(&mut self, args: &Map<String, Value>) -> ToolResult {
        let key = req_str(args, "key")?;
        self.entry(&key)?;
        let new_key = self.rename(&key, opt_str(args, "new_key"))?;
        if new_key == key {
            Ok(format!("'{key}' already has that key; nothing changed."))
        } else {
            Ok(format!(
                "Renamed '{key}' → '{new_key}' (unsaved); crossrefs updated."
            ))
        }
    }

    fn delete_entry(&mut self, args: &Map<String, Value>) -> ToolResult {
        let keys = key_list(args)?;
        for key in &keys {
            self.entry(key)?;
        }
        for key in &keys {
            self.app.delete_entry(key);
        }
        self.app.dirty = true;
        Ok(format!(
            "Deleted {} (unsaved; attached files are kept).",
            keys.join(", ")
        ))
    }

    fn set_groups(&mut self, args: &Map<String, Value>) -> ToolResult {
        let key = req_str(args, "key")?;
        self.entry(&key)?;
        let groups: Vec<String> = match args.get("groups") {
            Some(Value::Array(items)) => items
                .iter()
                .map(|v| v.as_str().map(|s| s.trim().to_string()))
                .collect::<Option<Vec<_>>>()
                .ok_or("`groups` must be a list of group names")?,
            _ => return Err("`groups` must be a list of group names".into()),
        };
        let groups: Vec<String> = groups.into_iter().filter(|g| !g.is_empty()).collect();
        let unknown: Vec<&String> = groups
            .iter()
            .filter(|g| find_group_node(&self.app.database.groups.root, g).is_none())
            .collect();
        if !unknown.is_empty() {
            return Err(format!(
                "Unknown group(s): {} (see list_groups)",
                unknown
                    .iter()
                    .map(|s| s.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        self.app.finish_assign_groups(&key, groups.clone());
        self.app.dirty = true;
        Ok(if groups.is_empty() {
            format!("Removed '{key}' from all groups (unsaved).")
        } else {
            format!("'{key}' is now in: {} (unsaved).", groups.join(", "))
        })
    }

    fn import_entry(&mut self, args: &Map<String, Value>) -> ToolResult {
        let source = req_str(args, "doi_or_url")?;
        let imported =
            crate::util::import::fetch(source.trim()).map_err(|e| format!("Import failed: {e}"))?;
        let key = self.app.insert_imported_entry(imported);
        let duplicates = self.duplicate_matches(&key);
        let entry = self.entry(&key)?;
        pretty(&json!({
            "added": key,
            "note": "unsaved; review the fields, then call save",
            "possible_duplicates": duplicates,
            "bibtex": self.entry_bibtex(entry),
        }))
    }

    fn undo(&mut self) -> ToolResult {
        if self.app.undo_stack.is_empty() {
            return Err("Nothing to undo".into());
        }
        self.app.status_message = None;
        self.app.undo();
        Ok(self
            .app
            .status_message
            .take()
            .unwrap_or_else(|| "Undid the last change.".into()))
    }

    fn save(&mut self, args: &Map<String, Value>) -> ToolResult {
        let force = opt_bool(args, "force").unwrap_or(false);
        let plan = self.app.prepare_save_plan(force).map_err(|e| match e {
            super::save::SaveError::ExternalChange => "Save refused: the .bib file changed on \
                disk since it was loaded. Call save with force: true to overwrite it (the disk \
                version is backed up to .bib.bak), or undo your changes so the new version is \
                reloaded."
                .to_string(),
            other => other.to_string(),
        })?;
        let renames: Vec<String> = plan
            .rename_preview()
            .into_iter()
            .map(|(from, to)| format!("{from} → {to}"))
            .collect();
        let keys_before: std::collections::HashSet<String> =
            self.app.database.entries.keys().cloned().collect();
        self.app.pending_save = Some(plan);
        self.app.status_message = None;
        let ok = self.app.save();
        let mut message = self.app.status_message.take().unwrap_or_default();
        if !ok {
            return Err(message);
        }
        let new_keys: Vec<&String> = self
            .app
            .database
            .entries
            .keys()
            .filter(|k| !keys_before.contains(*k))
            .collect();
        if !new_keys.is_empty() {
            message.push_str(&format!(
                "\nCitation keys regenerated by save actions; new keys: {}",
                new_keys
                    .iter()
                    .map(|k| k.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        if !renames.is_empty() {
            message.push_str(&format!("\nRenamed attachments:\n{}", renames.join("\n")));
        }
        Ok(message)
    }

    // ── Helpers ─────────────────────────────────────────────────────────

    fn entry(&self, key: &str) -> std::result::Result<&Entry, String> {
        self.app
            .database
            .entries
            .get(key)
            .ok_or_else(|| format!("No entry with key '{key}' (use search_entries to find keys)"))
    }

    /// The entry as it is (or will be) written: its original text when
    /// unmodified, otherwise re-serialized.
    fn entry_bibtex(&self, entry: &Entry) -> String {
        let original = match self.app.database.raw_file.items.get(entry.raw_index) {
            Some(RawItem::Entry(raw)) => Some(raw),
            _ => None,
        };
        match original {
            Some(raw) if !entry.dirty => raw.raw_text.trim_end().to_string() + "\n",
            _ => serialize_entry(entry, true, false, original),
        }
    }

    fn subset(&self, keys: &[String]) -> crate::bib::model::Database {
        let mut db = self.app.database.clone();
        let wanted: std::collections::HashSet<&String> = keys.iter().collect();
        db.entries.retain(|k, _| wanted.contains(k));
        db
    }

    /// The key the citation-key template gives `entry`.
    fn template_key(&self, entry: &Entry) -> String {
        let display_name = entry.entry_type.display_name();
        let template = self
            .app
            .resolve_citekey_template(&display_name.to_lowercase(), display_name);
        let mut fields = entry.fields.clone();
        fields
            .entry("entrytype".to_string())
            .or_insert_with(|| display_name.to_string());
        let key = generate_citekey(&template, &fields);
        if key.trim().is_empty() {
            format!("New_{display_name}")
        } else {
            key
        }
    }

    /// Rename `key` to `new_key`, or to its template key when `None`.
    /// Crossrefs and not-duplicate marks follow the rename.
    fn rename(
        &mut self,
        key: &str,
        new_key: Option<String>,
    ) -> std::result::Result<String, String> {
        let target = match new_key {
            Some(k) => {
                let k = k.trim().to_string();
                check_key(&k)?;
                if k != key && self.app.database.entries.contains_key(&k) {
                    return Err(format!("An entry with key '{k}' already exists"));
                }
                k
            }
            None => {
                let base = self.template_key(self.entry(key)?);
                self.app.unique_citekey(&base, key)
            }
        };
        if target == key {
            return Ok(target);
        }
        let item = self
            .app
            .rename_entry_key(key, &target)
            .ok_or_else(|| format!("No entry with key '{key}'"))?;
        let mapping = HashMap::from([(key.to_string(), target.clone())]);
        let mut undo = vec![item];
        undo.extend(self.app.update_key_references(&mapping));
        self.app.push_undo(UndoItem::Batch(undo));
        self.app.refresh_view();
        self.app.dirty = true;
        Ok(target)
    }

    fn duplicate_matches(&self, key: &str) -> Vec<Value> {
        find_matches_for(
            key,
            &self.app.database.entries,
            &self.app.config.duplicates.settings(),
            &self.app.not_duplicate_sets(),
        )
        .into_iter()
        .map(|(other, reason)| json!({ "key": other, "reason": reason.describe() }))
        .collect()
    }
}

/// Run the server on stdin/stdout.
pub fn serve_stdio(bib_path: PathBuf, config: Config) -> Result<()> {
    let mut server = McpServer::new(bib_path, config)?;
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    server.serve(stdin.lock(), stdout.lock())
}

// ── JSON helpers ────────────────────────────────────────────────────────

fn error_response(id: Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

fn pretty(value: &Value) -> ToolResult {
    serde_json::to_string_pretty(value).map_err(|e| e.to_string())
}

fn summary(entry: &Entry) -> Value {
    json!({
        "key": entry.citation_key,
        "type": entry.entry_type.display_name(),
        "author": entry.fields.get("author").or_else(|| entry.fields.get("editor")),
        "title": entry.fields.get("title"),
        "year": entry.fields.get("year"),
        "venue": entry.fields.get("journal")
            .or_else(|| entry.fields.get("booktitle"))
            .or_else(|| entry.fields.get("publisher"))
            .or_else(|| entry.fields.get("institution"))
            .or_else(|| entry.fields.get("school")),
    })
}

fn collect_names(node: &GroupNode, out: &mut Vec<String>) {
    for child in &node.children {
        out.push(child.group.name.clone());
        collect_names(child, out);
    }
}

/// Group memberships as stored in the entry's `groups` field.
fn memberships(entry: &Entry) -> Vec<String> {
    entry
        .fields
        .get("groups")
        .map(|g| {
            g.split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

/// The lower-cased field name, after checking that name and value can be written.
fn checked_field(name: &str, value: &str) -> std::result::Result<String, String> {
    let name = name.trim().to_lowercase();
    if let Some(problem) = field_name_error(&name) {
        return Err(format!("Field name '{name}' {problem}"));
    }
    if let Some(problem) = value_syntax_error(value) {
        return Err(format!("Value of '{name}' {problem}"));
    }
    Ok(name)
}

fn check_key(key: &str) -> std::result::Result<(), String> {
    if key.is_empty() {
        return Err("Citation key is empty".into());
    }
    if let Some(c) = key.chars().find(|c| {
        c.is_whitespace()
            || matches!(
                c,
                ',' | '{' | '}' | '(' | ')' | '"' | '#' | '%' | '\'' | '='
            )
    }) {
        return Err(format!("Citation key '{key}' contains '{c}'"));
    }
    Ok(())
}

fn opt_str(args: &Map<String, Value>, name: &str) -> Option<String> {
    args.get(name).and_then(Value::as_str).map(String::from)
}

fn req_str(args: &Map<String, Value>, name: &str) -> std::result::Result<String, String> {
    opt_str(args, name).ok_or_else(|| format!("Missing required argument `{name}`"))
}

fn opt_bool(args: &Map<String, Value>, name: &str) -> Option<bool> {
    args.get(name).and_then(Value::as_bool)
}

fn opt_usize(args: &Map<String, Value>, name: &str) -> Option<usize> {
    args.get(name).and_then(Value::as_u64).map(|n| n as usize)
}

/// `keys` (a list) or `key` (one key).
fn key_list(args: &Map<String, Value>) -> std::result::Result<Vec<String>, String> {
    match (args.get("keys"), args.get("key")) {
        (Some(Value::Array(items)), _) => {
            let keys: Option<Vec<String>> =
                items.iter().map(|v| v.as_str().map(String::from)).collect();
            keys.filter(|k| !k.is_empty())
                .ok_or_else(|| "`keys` must be a non-empty list of citation keys".into())
        }
        (Some(Value::String(k)), _) | (_, Some(Value::String(k))) => Ok(vec![k.clone()]),
        _ => Err("Missing required argument `key` (or `keys`)".into()),
    }
}

fn string_map(
    args: &Map<String, Value>,
    name: &str,
) -> std::result::Result<Vec<(String, String)>, String> {
    match args.get(name) {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Object(map)) => map
            .iter()
            .map(|(k, v)| match v {
                Value::String(s) => Ok((k.clone(), s.clone())),
                Value::Number(n) => Ok((k.clone(), n.to_string())),
                _ => Err(format!("`{name}.{k}` must be a string")),
            })
            .collect(),
        Some(_) => Err(format!("`{name}` must be an object of field → value")),
    }
}

// ── Tool catalogue ──────────────────────────────────────────────────────

fn tool_definitions() -> Vec<Value> {
    let key = json!({ "type": "string", "description": "Citation key" });
    let keys =
        json!({ "type": "array", "items": { "type": "string" }, "description": "Citation keys" });
    let read_only = json!({ "readOnlyHint": true, "openWorldHint": false });
    let edit = json!({ "readOnlyHint": false, "destructiveHint": false, "openWorldHint": false });
    vec![
        json!({
            "name": "library_info",
            "description": "Overview of the open library: path, entry count by type, groups, unsaved changes and parse warnings.",
            "inputSchema": { "type": "object", "properties": {} },
            "annotations": read_only,
        }),
        json!({
            "name": "search_entries",
            "description": "Fuzzy-search entries, best matches first. Space-separated terms must all match; `field:term` restricts a term to a field (author:, title:, year:, journal:, keywords:, ...). An empty query lists entries in library sort order. Returns key, type, author, title, year, venue.",
            "inputSchema": { "type": "object", "properties": {
                "query": { "type": "string", "description": "Search query, e.g. `author:smith neutron 2019`" },
                "group": { "type": "string", "description": "Only entries in this group" },
                "limit": { "type": "integer", "minimum": 1, "description": "Maximum results (default 25)" },
                "offset": { "type": "integer", "minimum": 0, "description": "Skip this many results (paging)" },
            } },
            "annotations": read_only,
        }),
        json!({
            "name": "get_entry",
            "description": "Full details of one or more entries: every field, groups, and the BibTeX text as it is (or will be) written.",
            "inputSchema": { "type": "object", "properties": { "key": key, "keys": keys } },
            "annotations": read_only,
        }),
        json!({
            "name": "list_groups",
            "description": "The JabRef group tree with entry counts per group.",
            "inputSchema": { "type": "object", "properties": {} },
            "annotations": read_only,
        }),
        json!({
            "name": "format_citation",
            "description": "Format entries as bibliography citations (styles: IEEEtranN, slidefooter; default from config).",
            "inputSchema": { "type": "object", "properties": {
                "key": key, "keys": keys,
                "style": { "type": "string", "enum": crate::util::citation::STYLES },
            } },
            "annotations": read_only,
        }),
        json!({
            "name": "find_duplicates",
            "description": "With `key`: entries that look like duplicates of it (same DOI/ISBN/eprint/URL or similar title). Without: every duplicate cluster in the library.",
            "inputSchema": { "type": "object", "properties": { "key": key } },
            "annotations": read_only,
        }),
        json!({
            "name": "check_save_actions",
            "description": "Dry run of the configured save actions (month/page normalization, escaping, etc.): the field changes the next save will make.",
            "inputSchema": { "type": "object", "properties": {
                "limit": { "type": "integer", "minimum": 1, "description": "Maximum changes listed (default 100)" },
            } },
            "annotations": read_only,
        }),
        json!({
            "name": "export",
            "description": "Export entries (default: all) as BibTeX, CSL-JSON or RIS text.",
            "inputSchema": { "type": "object", "properties": {
                "format": { "type": "string", "enum": ["bibtex", "csl-json", "ris"] },
                "keys": keys,
            } },
            "annotations": read_only,
        }),
        json!({
            "name": "add_entry",
            "description": "Add entries, either from BibTeX text (`bibtex`, may hold several entries) or from `entry_type` + `fields`. The citation key is generated from the library's key template unless `key` is given (or `keep_key` keeps the keys in the BibTeX text); keys are made unique. Reports likely duplicates. Unsaved until `save`.",
            "inputSchema": { "type": "object", "properties": {
                "bibtex": { "type": "string", "description": "One or more @Type{key, ...} entries" },
                "entry_type": { "type": "string", "description": "Article, Book, InProceedings, TechReport, PhdThesis, MastersThesis, Misc, InBook, InCollection, Proceedings, Unpublished, Booklet, Manual" },
                "fields": { "type": "object", "additionalProperties": { "type": "string" }, "description": "Field name → value (BibTeX/LaTeX markup allowed)" },
                "key": { "type": "string", "description": "Citation key to use instead of the template" },
                "keep_key": { "type": "boolean", "description": "Keep the keys written in `bibtex`" },
            } },
            "annotations": edit,
        }),
        json!({
            "name": "update_entry",
            "description": "Change an entry's fields: `set` adds or replaces fields (an empty value removes the field), `remove` deletes fields, `entry_type` changes the type, `regenerate_key` re-applies the citation-key template afterwards. Unsaved until `save`.",
            "inputSchema": { "type": "object", "required": ["key"], "properties": {
                "key": key,
                "set": { "type": "object", "additionalProperties": { "type": "string" } },
                "remove": { "type": "array", "items": { "type": "string" } },
                "entry_type": { "type": "string" },
                "regenerate_key": { "type": "boolean" },
            } },
            "annotations": edit,
        }),
        json!({
            "name": "rename_key",
            "description": "Change an entry's citation key to `new_key`, or regenerate it from the key template when `new_key` is omitted. Crossrefs follow. Unsaved until `save`.",
            "inputSchema": { "type": "object", "required": ["key"], "properties": {
                "key": key,
                "new_key": { "type": "string" },
            } },
            "annotations": edit,
        }),
        json!({
            "name": "delete_entry",
            "description": "Delete entries (attached files are kept). Can be undone until saved.",
            "inputSchema": { "type": "object", "properties": { "key": key, "keys": keys } },
            "annotations": { "readOnlyHint": false, "destructiveHint": true, "openWorldHint": false },
        }),
        json!({
            "name": "set_groups",
            "description": "Set the groups an entry belongs to (replaces its memberships; an empty list removes it from all groups). Groups must exist (see list_groups).",
            "inputSchema": { "type": "object", "required": ["key", "groups"], "properties": {
                "key": key,
                "groups": { "type": "array", "items": { "type": "string" } },
            } },
            "annotations": edit,
        }),
        json!({
            "name": "import_entry",
            "description": "Fetch an entry's metadata from a DOI, ISBN or publisher URL (Crossref and publisher sites) and add it with a template key and title-cased title. Reports likely duplicates. Unsaved until `save`.",
            "inputSchema": { "type": "object", "required": ["doi_or_url"], "properties": {
                "doi_or_url": { "type": "string" },
            } },
            "annotations": { "readOnlyHint": false, "destructiveHint": false, "openWorldHint": true },
        }),
        json!({
            "name": "undo",
            "description": "Undo the most recent unsaved change.",
            "inputSchema": { "type": "object", "properties": {} },
            "annotations": edit,
        }),
        json!({
            "name": "save",
            "description": "Write the library to its .bib file, applying the configured save actions (which may normalize fields and regenerate citation keys; new keys are reported), entry sorting and (if enabled) attachment renaming, exactly as bibtui's :w does. Fails if the file changed on disk since it was loaded unless `force` is true (the disk version is then backed up to .bib.bak).",
            "inputSchema": { "type": "object", "properties": {
                "force": { "type": "boolean" },
            } },
            "annotations": { "readOnlyHint": false, "destructiveHint": true, "openWorldHint": false },
        }),
    ]
}

#[cfg(test)]
#[path = "mcp_tests.rs"]
mod tests;
