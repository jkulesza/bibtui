use super::*;
use crate::config::defaults::default_config;
use pretty_assertions::assert_eq;
use tempfile::NamedTempFile;

const BIB: &str = r#"% Encoding: UTF-8

@Article{Smith2020,
  author  = {Smith, John},
  title   = {Neutron Transport Methods},
  year    = {2020},
  journal = {Nature},
  groups  = {Physics},
}

@Book{Doe2021,
  author    = {Doe, Jane},
  title     = {Rust Programming},
  year      = {2021},
  publisher = {ACM Press},
}

@InProceedings{Lee2019,
  author    = {Lee, Kim},
  title     = {A Chapter},
  year      = {2019},
  booktitle = {Proc},
  crossref  = {Doe2021},
}

@Comment{jabref-meta: databaseType:bibtex;}

@Comment{jabref-meta: grouping:
0 AllEntriesGroup:;
1 StaticGroup:Physics\;0\;1\;\;\;\;;
1 StaticGroup:Software\;0\;1\;\;\;\;;
}
"#;

fn server() -> (McpServer, NamedTempFile) {
    let mut tmp = NamedTempFile::new().unwrap();
    write!(tmp, "{}", BIB).unwrap();
    tmp.flush().unwrap();
    let mut config = default_config();
    config.duplicates.check_on_load = false;
    config.save.save_action_regenerate_citekeys = false;
    let server = McpServer::new(tmp.path().to_path_buf(), config).unwrap();
    (server, tmp)
}

/// Call a tool; returns (text, is_error).
fn call(server: &mut McpServer, name: &str, args: Value) -> (String, bool) {
    let response = server
        .handle_message(&json!({
            "jsonrpc": "2.0", "id": 7, "method": "tools/call",
            "params": { "name": name, "arguments": args },
        }))
        .unwrap();
    let result = &response["result"];
    let text = result["content"][0]["text"].as_str().unwrap().to_string();
    (text, result["isError"].as_bool().unwrap_or(false))
}

fn ok(server: &mut McpServer, name: &str, args: Value) -> String {
    let (text, is_error) = call(server, name, args);
    assert!(!is_error, "{name} failed: {text}");
    text
}

fn ok_json(server: &mut McpServer, name: &str, args: Value) -> Value {
    serde_json::from_str(&ok(server, name, args)).unwrap()
}

fn disk(tmp: &NamedTempFile) -> String {
    std::fs::read_to_string(tmp.path()).unwrap()
}

// ── Protocol ────────────────────────────────────────────────────────────

#[test]
fn test_initialize_negotiates_version() {
    let (mut s, _tmp) = server();
    let r = s
        .handle_message(&json!({"jsonrpc":"2.0","id":1,"method":"initialize",
            "params":{"protocolVersion":"2024-11-05","capabilities":{},"clientInfo":{"name":"t","version":"1"}}}))
        .unwrap();
    assert_eq!(r["result"]["protocolVersion"], "2024-11-05");
    assert_eq!(r["result"]["serverInfo"]["name"], "bibtui");
    assert!(r["result"]["capabilities"]["tools"].is_object());

    let r = s
        .handle_message(&json!({"jsonrpc":"2.0","id":2,"method":"initialize",
            "params":{"protocolVersion":"1999-01-01"}}))
        .unwrap();
    assert_eq!(r["result"]["protocolVersion"], PROTOCOL_VERSIONS[0]);
}

#[test]
fn test_notifications_get_no_reply_and_unknown_methods_error() {
    let (mut s, _tmp) = server();
    assert!(s
        .handle_message(&json!({"jsonrpc":"2.0","method":"notifications/initialized"}))
        .is_none());
    let r = s
        .handle_message(&json!({"jsonrpc":"2.0","id":3,"method":"no/such"}))
        .unwrap();
    assert_eq!(r["error"]["code"], -32601);
    let r = s
        .handle_message(
            &json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"nope"}}),
        )
        .unwrap();
    assert_eq!(r["error"]["code"], -32602);
}

#[test]
fn test_tools_list_has_schemas() {
    let (mut s, _tmp) = server();
    let r = s
        .handle_message(&json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}))
        .unwrap();
    let tools = r["result"]["tools"].as_array().unwrap();
    assert!(tools.len() >= 15);
    for tool in tools {
        assert!(tool["name"].is_string());
        assert!(tool["description"].is_string());
        assert_eq!(tool["inputSchema"]["type"], "object");
    }
}

#[test]
fn test_serve_reads_lines_and_writes_one_response_each() {
    let (mut s, _tmp) = server();
    let input = concat!(
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#,
        "\n",
        r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
        "\n\n",
        "not json\n",
        r#"{"jsonrpc":"2.0","id":2,"method":"ping"}"#,
        "\n",
    );
    let mut out = Vec::new();
    s.serve(input.as_bytes(), &mut out).unwrap();
    let lines: Vec<Value> = String::from_utf8(out)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(lines.len(), 3);
    assert_eq!(lines[0]["id"], 1);
    assert_eq!(lines[1]["error"]["code"], -32700);
    assert_eq!(lines[2]["id"], 2);
}

// ── Reading ─────────────────────────────────────────────────────────────

#[test]
fn test_library_info() {
    let (mut s, _tmp) = server();
    let info = ok_json(&mut s, "library_info", json!({}));
    assert_eq!(info["entries"], 3);
    assert_eq!(info["groups"], 2);
    assert_eq!(info["unsaved_changes"], false);
}

#[test]
fn test_search_with_field_syntax_group_and_paging() {
    let (mut s, _tmp) = server();
    let r = ok_json(&mut s, "search_entries", json!({"query": "author:smith"}));
    assert_eq!(r["total_matches"], 1);
    assert_eq!(r["entries"][0]["key"], "Smith2020");
    assert_eq!(r["entries"][0]["venue"], "Nature");

    let r = ok_json(
        &mut s,
        "search_entries",
        json!({"query": "", "group": "Physics"}),
    );
    assert_eq!(r["total_matches"], 1);

    let r = ok_json(&mut s, "search_entries", json!({"limit": 1, "offset": 1}));
    assert_eq!(r["total_matches"], 3);
    assert_eq!(r["returned"], 1);

    let (text, err) = call(&mut s, "search_entries", json!({"group": "Nope"}));
    assert!(err && text.contains("No group"));
}

#[test]
fn test_get_entry_returns_original_text_when_unmodified() {
    let (mut s, _tmp) = server();
    let e = ok_json(&mut s, "get_entry", json!({"key": "Doe2021"}));
    assert_eq!(e["fields"]["publisher"], "ACM Press");
    assert!(e["bibtex"]
        .as_str()
        .unwrap()
        .starts_with("@Book{Doe2021,\n  author    = {Doe, Jane},"));
    let both = ok_json(&mut s, "get_entry", json!({"keys": ["Doe2021", "Lee2019"]}));
    assert_eq!(both.as_array().unwrap().len(), 2);
    let (text, err) = call(&mut s, "get_entry", json!({"key": "Missing"}));
    assert!(err && text.contains("No entry"));
}

#[test]
fn test_list_groups_counts_members() {
    let (mut s, _tmp) = server();
    let g = ok_json(&mut s, "list_groups", json!({}));
    assert_eq!(g["entries"], 3);
    assert_eq!(g["children"][0]["name"], "Physics");
    assert_eq!(g["children"][0]["entries"], 1);
}

#[test]
fn test_format_citation_and_export() {
    let (mut s, _tmp) = server();
    let c = ok(&mut s, "format_citation", json!({"key": "Smith2020"}));
    assert!(c.contains("J. Smith") && c.contains("Nature"), "{c}");
    let ris = ok(
        &mut s,
        "export",
        json!({"format": "ris", "keys": ["Doe2021"]}),
    );
    assert!(ris.contains("Rust Programming") && !ris.contains("Neutron"));
    let csl = ok(
        &mut s,
        "export",
        json!({"format": "csl-json", "keys": ["Doe2021"]}),
    );
    assert!(serde_json::from_str::<Value>(&csl).is_ok());
    let bib = ok(&mut s, "export", json!({}));
    assert_eq!(bib.matches('@').count(), 3);
}

/// A library in its own directory with `fileDirectory` PDF, and its server.
fn file_server() -> (McpServer, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("PDF")).unwrap();
    for name in ["ok.pdf", "PhD-Thesis_2011_Kempf.pdf"] {
        std::fs::write(dir.path().join("PDF").join(name), b"x").unwrap();
    }
    let bib = dir.path().join("refs.bib");
    std::fs::write(
        &bib,
        r#"@Article{Good, title = {Fine}, file = {:ok.pdf:PDF}, groups = {Physics}}

@PhdThesis{Kempf, title = {Thesis}, year = {2011}, file = {:ok.pdf:PDF;:PhD-Thesis_Kempf.pdf:PDF}}

@Misc{Site, title = {A Website}, groups = {Physics}}

@Book{Bare, title = {A Book}, file = {}}

@Comment{jabref-meta: fileDirectory:PDF;}

@Comment{jabref-meta: grouping:
0 AllEntriesGroup:;
1 StaticGroup:Physics\;0\;1\;\;\;\;;
}
"#,
    )
    .unwrap();
    let mut config = default_config();
    config.duplicates.check_on_load = false;
    (McpServer::new(bib, config).unwrap(), dir)
}

fn keys_in(category: &Value) -> Vec<String> {
    let mut keys: Vec<String> = category["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["key"].as_str().unwrap().to_string())
        .collect();
    keys.sort();
    keys
}

#[test]
fn test_check_files_reports_missing_and_broken_with_suggestions() {
    let (mut s, dir) = file_server();
    let r = ok_json(&mut s, "check_files", json!({}));
    assert_eq!(r["entries_checked"], 4);
    assert_eq!(keys_in(&r["no_file"]), ["Bare", "Site"]);
    assert_eq!(r["broken"]["total"], 1);
    assert!(r.get("orphans").is_none());
    let e = &r["broken"]["entries"][0];
    assert_eq!(
        (&e["key"], &e["type"], &e["title"], &e["year"]),
        (
            &json!("Kempf"),
            &json!("PhdThesis"),
            &json!("Thesis"),
            &json!("2011")
        )
    );
    let resolved = dir.path().join("PDF").join("PhD-Thesis_Kempf.pdf");
    assert_eq!(
        e["broken_links"],
        json!([{
            "link": "PhD-Thesis_Kempf.pdf",
            "resolved": resolved.display().to_string(),
            "file_type": "PDF",
            "suggestions": ["PhD-Thesis_2011_Kempf.pdf"],
        }])
    );

    // Fixing the link with update_entry clears the report before saving.
    ok(
        &mut s,
        "update_entry",
        json!({"key": "Kempf", "set": {"file": ":PhD-Thesis_2011_Kempf.pdf:PDF"}}),
    );
    let r = ok_json(
        &mut s,
        "check_files",
        json!({"categories": ["broken", "orphans"]}),
    );
    assert_eq!(r["broken"]["total"], 0);
    assert_eq!(r["orphans"]["total"], 0);
    assert!(r.get("no_file").is_none());
}

#[test]
fn test_check_files_filters_paging_and_orphans() {
    let (mut s, _dir) = file_server();
    let r = ok_json(&mut s, "check_files", json!({"exclude_types": ["misc"]}));
    assert_eq!(keys_in(&r["no_file"]), ["Bare"]);
    let r = ok_json(&mut s, "check_files", json!({"entry_types": ["Misc"]}));
    assert_eq!(r["entries_checked"], 1);
    assert_eq!(keys_in(&r["no_file"]), ["Site"]);
    let r = ok_json(&mut s, "check_files", json!({"group": "Physics"}));
    assert_eq!(r["entries_checked"], 2);
    assert_eq!(keys_in(&r["no_file"]), ["Site"]);
    assert_eq!(r["broken"]["total"], 0);
    let r = ok_json(&mut s, "check_files", json!({"limit": 1, "offset": 1}));
    assert_eq!(r["no_file"]["total"], 2);
    assert_eq!(r["no_file"]["returned"], 1);
    assert_eq!(r["broken"]["returned"], 0);
    // A file linked from an entry outside the filter is not an orphan.
    let r = ok_json(
        &mut s,
        "check_files",
        json!({"categories": ["orphans"], "entry_types": ["Book"]}),
    );
    assert_eq!(r["orphans"]["files"], json!(["PhD-Thesis_2011_Kempf.pdf"]));

    for args in [
        json!({"categories": ["nope"]}),
        json!({"categories": "broken"}),
        json!({"entry_types": [1]}),
        json!({"group": "Nope"}),
    ] {
        assert!(call(&mut s, "check_files", args.clone()).1, "{args}");
    }
}

#[test]
fn test_search_by_field_presence() {
    let (mut s, _dir) = file_server();
    let r = ok_json(&mut s, "search_entries", json!({"query": "missing:file"}));
    assert_eq!(keys_in(&r), ["Bare", "Site"]);
    let r = ok_json(&mut s, "search_entries", json!({"query": "has:file"}));
    assert_eq!(keys_in(&r), ["Good", "Kempf"]);
}

#[test]
fn test_export_to_file() {
    let (mut s, dir) = file_server();
    let out = dir.path().join("out.bib");
    let path = out.display().to_string();
    let text = ok(&mut s, "export", json!({}));
    let message = ok(&mut s, "export", json!({"output_path": path}));
    assert!(!message.contains("@Article"), "{message}");
    assert_eq!(std::fs::read_to_string(&out).unwrap(), text);

    // An existing file is replaced only on request.
    let args = json!({"output_path": path, "keys": ["Good"]});
    let (message, is_error) = call(&mut s, "export", args);
    assert!(is_error && message.contains("overwrite"), "{message}");
    assert_eq!(std::fs::read_to_string(&out).unwrap(), text);
    ok(
        &mut s,
        "export",
        json!({"output_path": path, "keys": ["Good"], "overwrite": true}),
    );
    assert!(std::fs::read_to_string(&out).unwrap().len() < text.len());

    // Never the open library, and never a path relative to who knows what.
    let bib = dir.path().join("refs.bib");
    let before = std::fs::read(&bib).unwrap();
    let args = json!({"output_path": bib.display().to_string(), "overwrite": true});
    assert!(call(&mut s, "export", args).1);
    assert_eq!(std::fs::read(&bib).unwrap(), before);
    assert!(call(&mut s, "export", json!({"output_path": "rel.bib"})).1);
}

// ── Editing and saving ──────────────────────────────────────────────────

#[test]
fn test_add_entry_from_fields_generates_key_and_saves() {
    let (mut s, tmp) = server();
    let text = ok(
        &mut s,
        "add_entry",
        json!({"entry_type": "Article", "fields": {
            "author": "Kulesza, Joel", "title": "Monte Carlo", "year": "2022", "journal": "ANE"
        }}),
    );
    assert!(text.contains("(unsaved)"));
    let key = s
        .app
        .database
        .entries
        .keys()
        .find(|k| k.contains("Kulesza"))
        .cloned()
        .expect("template key uses the author");
    assert!(!disk(&tmp).contains("Monte Carlo"));

    ok(&mut s, "save", json!({}));
    let saved = disk(&tmp);
    assert!(saved.contains(&format!("{{{key},")) && saved.contains("Monte Carlo"));
    // Untouched entries are written back byte for byte.
    assert!(saved
        .contains("@Book{Doe2021,\n  author    = {Doe, Jane},\n  title     = {Rust Programming},"));
    assert_eq!(
        ok_json(&mut s, "library_info", json!({}))["unsaved_changes"],
        false
    );
}

#[test]
fn test_add_entry_from_bibtex_keep_key_and_uniqueness() {
    let (mut s, _tmp) = server();
    let bib = "@Misc{Doe2021, title = {Clash}}\n@Misc{Fresh1, title = {New}}";
    let r = ok(
        &mut s,
        "add_entry",
        json!({"bibtex": bib, "keep_key": true}),
    );
    assert!(r.contains("Doe2021_2") && r.contains("Fresh1"), "{r}");
    assert_eq!(s.app.database.entries.len(), 5);

    let (text, err) = call(&mut s, "add_entry", json!({"bibtex": "not bibtex"}));
    assert!(err, "{text}");
    let (text, err) = call(
        &mut s,
        "add_entry",
        json!({"entry_type": "Misc", "fields": {"title": "{unbalanced"}}),
    );
    assert!(err && text.contains("title"), "{text}");
}

#[test]
fn test_add_entry_reports_duplicates() {
    let (mut s, _tmp) = server();
    let r = ok(
        &mut s,
        "add_entry",
        json!({"entry_type": "Book", "fields": {"title": "Rust Programming", "author": "Doe, Jane", "year": "2021"}}),
    );
    assert!(r.contains("\"key\": \"Doe2021\""), "{r}");
}

#[test]
fn test_update_entry_set_remove_type_and_undo() {
    let (mut s, _tmp) = server();
    ok(
        &mut s,
        "update_entry",
        json!({"key": "Doe2021", "set": {"Edition": "2", "year": "2022"}, "remove": ["publisher"], "entry_type": "Misc"}),
    );
    let e = &s.app.database.entries["Doe2021"];
    assert_eq!(e.fields["edition"], "2");
    assert_eq!(e.fields["year"], "2022");
    assert!(!e.fields.contains_key("publisher"));
    assert_eq!(e.entry_type, EntryType::Misc);
    assert!(e.dirty);

    ok(&mut s, "undo", json!({}));
    let e = &s.app.database.entries["Doe2021"];
    assert_eq!(e.fields["year"], "2021");
    assert_eq!(e.fields["publisher"], "ACM Press");
    assert_eq!(e.entry_type, EntryType::Book);
    assert!(!s.app.dirty);
    let (_, err) = call(&mut s, "undo", json!({}));
    assert!(err);
}

#[test]
fn test_update_entry_groups_field_updates_memberships() {
    let (mut s, _tmp) = server();
    ok(
        &mut s,
        "update_entry",
        json!({"key": "Doe2021", "set": {"groups": "Software"}}),
    );
    assert_eq!(
        s.app.database.entries["Doe2021"].group_memberships,
        vec!["Software"]
    );
}

#[test]
fn test_rename_key_explicit_regenerated_and_crossrefs() {
    let (mut s, _tmp) = server();
    ok(
        &mut s,
        "rename_key",
        json!({"key": "Doe2021", "new_key": "Doe_Rust"}),
    );
    assert!(s.app.database.entries.contains_key("Doe_Rust"));
    assert_eq!(
        s.app.database.entries["Lee2019"].fields["crossref"],
        "Doe_Rust"
    );

    let (text, err) = call(
        &mut s,
        "rename_key",
        json!({"key": "Lee2019", "new_key": "Doe_Rust"}),
    );
    assert!(err && text.contains("already exists"));
    let (_, err) = call(
        &mut s,
        "rename_key",
        json!({"key": "Lee2019", "new_key": "has space"}),
    );
    assert!(err);

    let r = ok(&mut s, "rename_key", json!({"key": "Doe_Rust"}));
    assert!(r.contains("→"), "{r}");
    assert!(!s.app.database.entries.contains_key("Doe_Rust"));
}

#[test]
fn test_delete_entry_and_save() {
    let (mut s, tmp) = server();
    ok(&mut s, "delete_entry", json!({"keys": ["Doe2021"]}));
    assert!(!s.app.database.entries.contains_key("Doe2021"));
    ok(&mut s, "save", json!({}));
    assert!(!disk(&tmp).contains("@Book{Doe2021"));
    assert!(disk(&tmp).contains("@Article{Smith2020"));
}

#[test]
fn test_set_groups_validates_names() {
    let (mut s, tmp) = server();
    ok(
        &mut s,
        "set_groups",
        json!({"key": "Doe2021", "groups": ["Software", "Physics"]}),
    );
    assert_eq!(
        s.app.database.entries["Doe2021"].fields["groups"],
        "Software,Physics"
    );
    let (text, err) = call(
        &mut s,
        "set_groups",
        json!({"key": "Doe2021", "groups": ["Nope"]}),
    );
    assert!(err && text.contains("Unknown group"));
    ok(&mut s, "save", json!({}));
    assert!(disk(&tmp).contains("Software,Physics"));
}

#[test]
fn test_save_refuses_external_change_unless_forced() {
    let (mut s, tmp) = server();
    ok(
        &mut s,
        "update_entry",
        json!({"key": "Doe2021", "set": {"note": "mine"}}),
    );
    std::fs::write(tmp.path(), BIB.replace("Nature", "Science")).unwrap();

    let (text, err) = call(&mut s, "save", json!({}));
    assert!(err && text.contains("force"), "{text}");
    assert!(disk(&tmp).contains("Science"));

    ok(&mut s, "save", json!({"force": true}));
    assert!(disk(&tmp).contains("mine"));
}

#[test]
fn test_clean_library_reloads_after_external_change() {
    let (mut s, tmp) = server();
    std::fs::write(
        tmp.path(),
        format!("{BIB}\n@Misc{{External1,\n  title = {{Added elsewhere}},\n}}\n"),
    )
    .unwrap();
    let text = ok(&mut s, "get_entry", json!({"key": "External1"}));
    assert!(text.starts_with("(Library reloaded"));
}

#[test]
fn test_check_save_actions_and_find_duplicates() {
    let (mut s, _tmp) = server();
    let r = ok(&mut s, "check_save_actions", json!({}));
    assert!(!r.is_empty());
    let r = ok(&mut s, "find_duplicates", json!({}));
    assert!(r.contains("No duplicate clusters"));
    ok(
        &mut s,
        "add_entry",
        json!({"bibtex": "@Book{X, title = {Rust Programming}, author = {Doe, Jane}, year = {2021}}", "keep_key": true}),
    );
    let r = ok(&mut s, "find_duplicates", json!({"key": "X"}));
    assert!(r.contains("Doe2021"), "{r}");
}

#[test]
fn test_save_reports_regenerated_keys() {
    let (mut s, _tmp) = server();
    s.app.config.save.save_action_regenerate_citekeys = true;
    ok(
        &mut s,
        "update_entry",
        json!({"key": "Doe2021", "set": {"note": "x"}}),
    );
    let r = ok(&mut s, "save", json!({}));
    assert!(r.contains("new keys:"), "{r}");
}

#[test]
fn test_batch_requests_and_argument_errors() {
    let (mut s, _tmp) = server();
    let input = concat!(
        r#"[{"jsonrpc":"2.0","id":1,"method":"ping"},{"jsonrpc":"2.0","method":"notifications/initialized"}]"#,
        "\n",
        r#"[{"jsonrpc":"2.0","method":"notifications/initialized"}]"#,
        "\n",
    );
    let mut out = Vec::new();
    s.serve(input.as_bytes(), &mut out).unwrap();
    let text = String::from_utf8(out).unwrap();
    assert_eq!(text.lines().count(), 1);
    let reply: Value = serde_json::from_str(text.trim()).unwrap();
    assert_eq!(reply.as_array().unwrap().len(), 1);

    for (tool, args) in [
        ("get_entry", json!({})),
        ("get_entry", json!({"keys": []})),
        ("export", json!({"format": "docx"})),
        ("delete_entry", json!({"key": "Missing"})),
        ("update_entry", json!({"key": "Doe2021", "remove": "note"})),
        (
            "update_entry",
            json!({"key": "Doe2021", "set": {"bad name": "x"}}),
        ),
        (
            "update_entry",
            json!({"key": "Doe2021", "set": {"note": ["x"]}}),
        ),
        ("set_groups", json!({"key": "Doe2021"})),
        ("add_entry", json!({"fields": {"title": "x"}})),
        ("add_entry", json!({"bibtex": "% only a comment"})),
        ("import_entry", json!({})),
    ] {
        let (text, err) = call(&mut s, tool, args.clone());
        assert!(err, "{tool} {args} should fail: {text}");
    }
    assert_eq!(s.app.database.entries.len(), 3);
}

#[test]
fn test_update_noop_and_regenerate_key() {
    let (mut s, _tmp) = server();
    let r = ok(
        &mut s,
        "update_entry",
        json!({"key": "Doe2021", "set": {"year": "2021"}}),
    );
    assert!(r.contains("No changes"), "{r}");
    let r = ok(
        &mut s,
        "update_entry",
        json!({"key": "Doe2021", "set": {"year": "2023", "edition": 3}, "regenerate_key": true}),
    );
    assert!(r.contains("Citation key is now"), "{r}");
    assert!(!s.app.database.entries.contains_key("Doe2021"));
    let r = ok(
        &mut s,
        "set_groups",
        json!({"key": "Smith2020", "groups": []}),
    );
    assert!(r.contains("all groups"));
    let r = ok(
        &mut s,
        "rename_key",
        json!({"key": "Smith2020", "new_key": "Smith2020"}),
    );
    assert!(r.contains("nothing changed"));
}
