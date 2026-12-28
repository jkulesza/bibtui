use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use clap::Parser;

use bibtui::bib::encoding::decode;
use bibtui::bib::parser::{build_database, parse_bib_file};
use bibtui::util::file_links::{broken_file_links, missing_file_links};
use bibtui::util::path::expand_tilde;
use bibtui::{app, config, tui};

#[derive(Parser, Debug)]
#[command(name = "bibtui", version = env!("GIT_VERSION"), about = "A TUI BibTeX manager")]
struct Cli {
    /// Path to .bib file
    #[arg()]
    bib_file: Option<String>,

    /// Path to config file
    #[arg(short, long)]
    config: Option<String>,

    /// Run as a Model Context Protocol server on stdin/stdout (for AI
    /// assistants such as Claude) instead of opening the TUI
    #[arg(long)]
    mcp: bool,

    /// Print the sorted citation keys of entries with no attached file, then exit
    #[arg(long, conflicts_with_all = ["mcp", "broken_file_link"])]
    missing_file_link: bool,

    /// Print the sorted citation keys of entries with an attached file that
    /// does not exist, then exit
    #[arg(long, conflicts_with = "mcp")]
    broken_file_link: bool,
}

/// Resolve which .bib file to open: the CLI argument beats the config default.
/// Returns `None` when neither is given (open an empty library and prompt for
/// a path). A leading `~` is expanded to the home directory. A path that does
/// not exist yet is returned as-is — the app opens a blank library and creates
/// the file on first save.
fn resolve_bib_path(cli_arg: Option<String>, config_default: Option<&str>) -> Option<PathBuf> {
    cli_arg
        .or_else(|| config_default.map(String::from))
        .map(|p| PathBuf::from(expand_tilde(&p)))
}

/// Print the citation keys selected by `--missing-file-link` or
/// `--broken-file-link`, one per line. Load problems go to stderr so stdout
/// holds only keys.
fn report_file_links(bib_path: &Path, broken: bool) -> Result<()> {
    let (content, _) = std::fs::read(bib_path)
        .map_err(anyhow::Error::from)
        .and_then(decode)
        .with_context(|| format!("Failed to read {}", bib_path.display()))?;
    let raw = parse_bib_file(&content)
        .with_context(|| format!("Failed to parse {}", bib_path.display()))?;
    let db = build_database(raw);
    for w in &db.raw_file.warnings {
        eprintln!("bibtui: line {}: {}", w.line, w.message);
    }
    if !db.duplicate_keys.is_empty() {
        eprintln!(
            "bibtui: duplicate citation key(s): {} (later copies are listed with a _dupN suffix)",
            db.duplicate_keys.join(", ")
        );
    }

    let keys = if broken {
        broken_file_links(&db, bib_path)
    } else {
        missing_file_links(&db)
    };
    let output: String = keys.iter().map(|k| format!("{k}\n")).collect();
    let mut stdout = std::io::stdout().lock();
    match stdout
        .write_all(output.as_bytes())
        .and_then(|()| stdout.flush())
    {
        // The reader (e.g. `head`) stopped early; that is not a failure.
        Err(e) if e.kind() == std::io::ErrorKind::BrokenPipe => Ok(()),
        result => result.context("Failed to write the report"),
    }
}

fn main() -> Result<()> {
    let cli = Cli::parse();

    // Load configuration
    let config = config::loader::load_config(cli.config.as_deref())?;

    let bib_path = resolve_bib_path(cli.bib_file, config.general.bib_file.as_deref());

    if cli.missing_file_link || cli.broken_file_link {
        let Some(bib_path) = bib_path else {
            anyhow::bail!(
                "--missing-file-link and --broken-file-link need a .bib file \
                 (as an argument or general.bib_file in the config)"
            );
        };
        return report_file_links(&bib_path, cli.broken_file_link);
    }

    if cli.mcp {
        let Some(bib_path) = bib_path else {
            anyhow::bail!(
                "--mcp needs a .bib file (as an argument or general.bib_file in the config)"
            );
        };
        return app::mcp::serve_stdio(bib_path, config);
    }

    let mut app = match bib_path {
        Some(bib_path) => app::App::new(bib_path, config)?,
        // No file specified — open an empty library and prompt the user for a
        // save path before they can do anything else.
        None => app::App::new_empty(config)?,
    };

    // Restore the terminal if the event loop panics, so the user is not left
    // in raw mode on the alternate screen.
    tui::install_panic_hook();

    // The guard undoes whatever setup completed, even if a later step fails.
    let (mut guard, mut terminal) = tui::setup_terminal()?;

    tui::event::watch_for_end();
    let result = app.run(&mut terminal);
    if result.is_err() {
        app.keep_unsaved_changes();
    }

    // Restore the terminal, attempting every step; the event loop's error
    // (if any) is the one returned.
    let (result, cleanup_error) = tui::finish(result, guard.restore());
    tui::report_worker_panics();
    if let Some(e) = cleanup_error {
        let _ = writeln!(
            std::io::stderr(),
            "bibtui: could not fully restore the terminal: {e}"
        );
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_cli_parses_positional_and_config_flag() {
        let cli = Cli::try_parse_from(["bibtui", "refs.bib", "--config", "c.yaml"]).unwrap();
        assert_eq!(cli.bib_file.as_deref(), Some("refs.bib"));
        assert_eq!(cli.config.as_deref(), Some("c.yaml"));
    }

    #[test]
    fn test_cli_parses_mcp_flag() {
        let cli = Cli::try_parse_from(["bibtui", "--mcp", "refs.bib"]).unwrap();
        assert!(cli.mcp);
        assert_eq!(cli.bib_file.as_deref(), Some("refs.bib"));
    }

    #[test]
    fn test_cli_parses_file_link_flags() {
        let cli = Cli::try_parse_from(["bibtui", "--missing-file-link", "refs.bib"]).unwrap();
        assert!(cli.missing_file_link && !cli.broken_file_link);
        let cli = Cli::try_parse_from(["bibtui", "--broken-file-link", "refs.bib"]).unwrap();
        assert!(cli.broken_file_link && !cli.missing_file_link);
    }

    #[test]
    fn test_cli_report_modes_are_mutually_exclusive() {
        let modes = ["--missing-file-link", "--broken-file-link", "--mcp"];
        for (i, a) in modes.iter().enumerate() {
            for b in &modes[i + 1..] {
                assert!(Cli::try_parse_from(["bibtui", a, b]).is_err(), "{a} {b}");
            }
        }
    }

    #[test]
    fn test_cli_no_args() {
        let cli = Cli::try_parse_from(["bibtui"]).unwrap();
        assert!(cli.bib_file.is_none());
        assert!(cli.config.is_none());
    }

    #[test]
    fn test_resolve_bib_path_none_given() {
        assert_eq!(resolve_bib_path(None, None), None);
    }

    #[test]
    fn test_resolve_bib_path_cli_arg_beats_config_default() {
        let resolved = resolve_bib_path(Some("refs.bib".to_string()), Some("default.bib"));
        assert_eq!(resolved, Some(PathBuf::from("refs.bib")));
    }

    #[test]
    fn test_resolve_bib_path_falls_back_to_config_default() {
        let resolved = resolve_bib_path(None, Some("default.bib"));
        assert_eq!(resolved, Some(PathBuf::from("default.bib")));
    }

    #[test]
    fn test_resolve_bib_path_expands_tilde_in_config_default() {
        if let Some(home) = dirs::home_dir() {
            let resolved = resolve_bib_path(None, Some("~/x.bib"));
            assert_eq!(resolved, Some(home.join("x.bib")));
        }
    }

    #[test]
    fn test_resolve_bib_path_expands_tilde_in_cli_arg() {
        if let Some(home) = dirs::home_dir() {
            let resolved = resolve_bib_path(Some("~/y.bib".to_string()), Some("~/x.bib"));
            assert_eq!(resolved, Some(home.join("y.bib")));
        }
    }

    #[test]
    fn test_resolve_bib_path_missing_file_is_returned_as_is() {
        // A nonexistent path is not an error: the app opens a blank library
        // and creates the file on first save.
        let resolved = resolve_bib_path(Some("/nonexistent/refs.bib".to_string()), None);
        assert_eq!(resolved, Some(PathBuf::from("/nonexistent/refs.bib")));
    }
}
