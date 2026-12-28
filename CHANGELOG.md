# Changelog

### 0.73.1

- **Fix: `:w!` writes a read-only `.bib` file on Windows**: it failed with "Access is denied", because Windows does not let a rename replace a read-only file. The file stays read-only afterwards.

### 0.73.0

- **One macOS download**: releases now have a single universal binary for Apple Silicon and Intel, `bibtui-<version>-macos-universal.tar.gz`, instead of one archive for each. Building both in one job also means a release waits for one macOS runner rather than two; 0.72.2 was held up when GitHub could not supply the second.
- **GitLab runs the same checks as GitHub and republishes its releases**: GitLab CI now also runs the Windows tests and builds the RPM, and on a tag it copies the files of the GitHub release instead of building its own, which were unsigned and could lack macOS binaries. macOS tests run only on GitHub.
- **Fix: a linked folder is never renamed**: with `sync_filenames`, or `F`, an attachment pointing at a folder had the whole folder renamed to `citekey.pdf`.
- **Fix: an attachment name that is taken no longer blocks saving**: with `sync_filenames`, removing the first of several attachments, or two keys differing only in case, made every save fail. Such an attachment now keeps its name, and files that trade names within a library are renamed in the right order.
- **Fix: an import with a stray brace no longer blocks saving**: braces without a partner in imported text, such as an abstract, are removed.
- **Fix: a new library cannot take over an existing file**: entering an existing path at "Save new library as" offered `:w!`, which emptied that file. The prompt now asks for another name.
- **Fix: group names cannot contain braces**: an unmatched one made the whole group tree unreadable on the next load.
- **Fix: `Tab` no longer erases typed text**: when the matching values differed in case (`Elsevier`, `elsevier Science`), completing `els` emptied the field.
- **Fix: choosing a file or link returns to the detail view**: after the `o` or `w` picker the keys went to the entry list behind it, so `dd` offered to delete the entry.
- **Fix: Ctrl with a letter no longer runs the plain key**: `Ctrl-D` deleted a field and `Ctrl-C` regenerated the citation key in the detail view, and `Ctrl-D` twice acted as `dd` in the list.
- **Fix: a finished key sequence no longer runs into the next**: in the field editor `fd` followed by `w` deleted a word, as if `dw` had been typed.
- **Fix: custom key bindings can unbind keys and tell `G` from `g`**: `"None"` left the built-in command in place, and a binding for a capital letter applied to the lowercase one.
- **Fix: undo no longer leaves a duplicate key unrepaired**: the next save kept the duplicate in the file, and the one after it was refused.
- **Fix: a read-only `.bib` file is not overwritten**: the first save replaced it and every later one failed on the backup. Use `:w!` to write it anyway.
- **Fix: a value that cannot be saved is no longer lost**: moving to another field with `Down` or `j` dropped the text although the message said "Not saved". The editor now stays on it.
- **Fix: name disambiguation keeps different people apart**: `Smith, John` and `Smith, Jane A.` were offered as one person because their initials agree. `Smith, J.` is left out when it could be either.
- **Fix: open-access PDFs are found again**: Unpaywall refuses requests without a real email address, so every lookup failed silently. Set yours in the new `import.unpaywall_email`; until then Unpaywall is not contacted.
- **Fix: accents such as `\'{e}` are shown as Unicode**: only the form with outer braces, `{\'{e}}`, was.
- **Fix: CSL-JSON and RIS exports no longer contain LaTeX**: `M{\"u}ller`, `\&` and `{IEEE}` were exported as written, and are now `Müller`, `&` and `IEEE`.
- **Fix: `×` and `±` are saved as valid LaTeX**: `\times{}` and `\pm{}` were written without the math mode they need.
- **Fix: links in `\url{…}` survive saving**: `_`, `%` and `&` in them were escaped, which broke the address. The same goes for `\href`, `\nolinkurl` and `\path`.
- **Fix: changing the journal is no longer undone on save**: with `save_action_abbreviate_journal`, `journal` was rebuilt from the old `journal_full`.
- **Fix: searching for a title with a colon finds it**: `MCNP: A General Code` was read as a search in a field called `mcnp`.
- **Fix: imported titles contain no HTML**: `<i>k</i> &amp;` from Crossref was stored as `<I>k</i> &Amp;`. Subscripts and superscripts become LaTeX math.
- **Fix: imports accept DOIs as they are usually written**: `doi:10.…`, `DOI 10.…`, `doi.org/10.…` and `https://www.doi.org/10.…` were not recognized.
- **Fix: links for DOIs with `#`, `<` or `>` work**: these characters were not encoded, so older DOIs opened the wrong page and could not be imported.
- **Fix: braces are counted as in BibTeX**: a valid `{C:\}` made its entry unreadable, and an unbalanced `\{` was accepted in the editor. Files that already contain one still load.
- **Fix: `:sort` no longer changes the default sort**: the next change of any setting stored the temporary sort as the default. `Esc` now returns to a default set during the session.
- **Fix: citations show months such as `June/July`, `10 March` or `6`**: anything but a single month name was cited as `??.`.
- **Fix: `:abbr` in citation key templates counts words such as `{MCNP}` and `(Annual)`**: they were left out. Keys using it may change when they are next regenerated.
- **Fix: files with Windows line breaks keep them**: changed entries were written with Unix line breaks, which left the file mixed.
- **Fix: `@String` names such as `phys:rev` work**: the definition was skipped, and entries using it were not shown.
- **Fix: duplicating an entry keeps its `@String` references**: the copy had their text instead of `journal = nse`.
- **Fix: renaming a key updates `xref`, `xdata`, `related` and `entryset`**: only `crossref` followed the new key.
- **Fix: renaming a JabRef search or automatic group is saved**: the old name was written to the file.
- **Fix: `.bib` files in Windows-1252 or Latin-1 open**: they were refused. Saving converts them to UTF-8, which the status bar says on opening.
- **Fix: unsaved changes survive a closed terminal**: they are written to `<name>.bib.recovered` when the terminal closes, bibtui is terminated, or an MCP client disconnects without saving.

### 0.72.2

- **Fix: the ordinals save action no longer crashes on text like `10–20`**: it looked at the two bytes after a number, which panicked when they split a multibyte character such as an en dash or a degree sign.
- **Fix: dates without a four-digit year are left alone**: the date save action turned `3/20` into `0020-03` and `12.5.99` into `0099-05-12`.
- **Fix: underscores in `$$...$$` are not escaped**: the underscore save action treated display math as ordinary text.
- **Fix: `[authIniN]` works with more than N authors**: the leftover-character count underflowed and gave wrong keys.
- **Fix: `[authIniN]` counts accented letters as one character**: later authors were left out of the key when earlier surnames began with one.
- **Fix: plain paths in a list of files are kept**: in `file = {a.pdf;b.pdf}` links without colons were ignored, and lost when an attachment was added, edited or renamed.
- **Fix: a repeated field uses its first value, as in BibTeX**: the last one won without notice. `:warnings` now lists repeats; the extra value is still dropped if the entry is changed and saved. The startup message says "field value problem(s)" instead of "@String reference problem(s)".
- **Fix: names wrapped over lines are normalized correctly**: a line break inside a name was not seen as a space.
- **Fix: the author column shows whole surnames**: `Guido van Rossum` showed as `Rossum`, `John Smith Jr.` as `Jr.`, and `Erd{\H o}s` was cut at the space.
- **Fix: `and others` shows as "et al." in the author column**: it was shown as if it were a second author.
- **Fix: duplicates are found whichever way round names are written**: `Guido van Rossum` and `van Rossum, Guido` counted as different authors.
- **Fix: title case leaves protected text alone**: it changed words in the middle of a brace group, formulas such as `$K_{eff}$`, and command names such as `\LaTeX`.
- **Fix: title case handles words next to punctuation**: `(monte carlo)` became `(monte Carlo)` and `mcnp:` was not recognized as an ignored word.
- **Fix: title-case ignore words may contain hyphens**: an entry such as `TRIPOLI-4` never matched.
- **Fix: `\left` in math no longer shows as `≤ft`**: commands that start with the name of another command were partly replaced.
- **Fix: display math shows no stray `$`**: `$$\alpha$$` left a dollar sign behind.
- **Fix: `\$` is shown as a dollar sign**: text between two of them was rendered as math.
- **Fix: `\%`, `\_` and `\#` are shown without the backslash**: only `\&` was.
- **Fix: links in citations are no longer typeset**: `~` became a space and `--` an en dash, breaking the DOI or URL.
- **Fix: citations keep name particles**: `Guido van Rossum` was cited as `G. Rossum` instead of `G. van Rossum`.
- **Fix: `and others` is cited as "et al."**: IEEEtranN citations listed it as an author.
- **Fix: exported page ranges are split correctly**: `10-1-10-9`, `100–115` and `100---115` gave wrong first and last pages.
- **Fix: exports split names correctly**: `Forster, III, Robert Arthur` was exported with the given name `III, Robert Arthur`, and `van` in `Guido van Rossum` went into the given name.
- **Fix: RIS values stay on one line**: a line break inside a field was written out and could be read as another tag.
- **Fix: organization authors are imported from Crossref**: authors without a family name were dropped.
- **Fix: imported conference papers and chapters get a `booktitle`**: the venue was stored as `journal`, which BibTeX does not use for them.
- **Fix: ISBN imports split names correctly**: `John Andrew Smith` was imported as `Andrew Smith, John`.
- **Fix: a DOI with ten digits is not taken for an ISBN**: for example `10.2172/4074`.
- **Fix: DOIs containing parentheses are read from PDFs**: `10.1016/S0029-5493(98)00123-4` was cut at the parenthesis.
- **Fix: Taylor & Francis links with `#...?...` import**: the part after `#` was kept in the DOI.
- **Fix: a changed entry type is always saved**: it was dropped if a field of the same entry was then edited and changed back.
- **Fix: regenerating never gives an empty citation key**: an entry without any of the fields its template uses keeps its key.
- **Fix: editing groups keeps memberships in groups missing from the tree**: they were removed when the dialog was confirmed; they are now listed in it.
- **Fix: an entry linking one file twice can be saved**: with `sync_filenames` on, bibtui tried to rename the file twice and the save failed. The file now keeps its name.
- **Fix: settings can be imported from a `~/` path**: `Tab` completed such paths but the import could not read them.
- **Fix: similar author names are grouped the same way every time**: the clusters could differ between runs and leave names out.
- **Fix: `l` at the end of a value ending in `é` no longer crashes the next edit**: the cursor was placed inside the character.
- **Fix: Backspace in Replace mode no longer crashes after deleting text**: it used positions from before the deletion.
- **Fix: shrinking the window with the field editor open no longer crashes**: the editor box was drawn outside a very small window.
- **Fix: the citation preview no longer crashes in very small windows**: it needed at least five rows.
- **Fix: editing a citation key template no longer crashes in very small windows**: the position of the help panel underflowed.

### 0.72.1

- **Fix: editing a file path no longer inserts `../`** (#66): changing an attachment's path by hand to a file that did not exist yet, or adding one, stored the name behind a run of `../` (for example `../../../../../../PhD-Thesis_2014_Roberts.pdf`), because the typed path was not read as relative to the file directory. A relative path is now kept as typed, unless it names a file found only in the working directory, where `Tab` completes paths. Absolute paths are still made relative, now also when the file or the file directory does not exist, or the `.bib` was opened by bare name.

### 0.72.0

- **MCP `check_files` tool** (#67): audits attachments. It lists entries with no file and entries with broken links (raw link, resolved path, type, and up to three similarly named files that no entry links to), and, on request, orphans: files no entry links to. Results can be limited by entry type or group and are paged.
- **`has:` and `missing:` search terms** (#67): `has:doi` finds entries where the field has a value, and `missing:file` (or `-has:file`) those where it does not, in the TUI and in MCP `search_entries`. A custom field named `has` or `missing` can no longer be searched by qualifier.
- **MCP `export` can write to a file** (#67): `output_path` writes the export instead of returning it. An existing file is replaced only with `overwrite: true`, and the open `.bib` file is never a valid destination. Because of this, `export` is no longer marked read-only, so a client may ask before running it.
- **Command-line file link reports** (#65): `--missing-file-link` prints the sorted citation keys of entries with no attached file, and `--broken-file-link` those with an attached file that does not exist, one per line, without opening the TUI. An entry with several attachments is broken if any of them does not exist. Paths are resolved as in the TUI (JabRef's `fileDirectory` if set, otherwise the `.bib` file's directory), and warnings go to stderr so the output can be piped.

### 0.71.1

- **Releases are all-or-nothing**: the macOS build jobs in the release workflow were marked `continue-on-error`, so when notarization failed (as it did for 0.71.0, after Apple's developer agreement expired) the run still reported success and published a release without macOS binaries. Every platform's build, signing, notarization and packaging must now succeed before the release job runs; if any fails, no release is published, and the other builds still finish so all failures are reported in one run.

### 0.71.0

- **MCP server for AI assistants** (`bibtui --mcp <file.bib>`): runs bibtui as a Model Context Protocol server on stdin/stdout instead of opening the TUI, so Claude or another MCP client can work with the library directly. Sixteen tools: `library_info`, `search_entries` (the TUI's fuzzy search with `field:term` syntax, group filter and paging), `get_entry`, `list_groups`, `format_citation`, `find_duplicates`, `check_save_actions` (dry run of the next save's field changes), `export` (BibTeX, CSL-JSON, RIS), `add_entry` (from BibTeX text or type + fields, with a template key and duplicate warnings), `update_entry`, `rename_key` (crossrefs follow), `delete_entry`, `set_groups`, `import_entry` (DOI, ISBN or URL), `undo` and `save`. Every tool runs through the same `App` as the TUI, so key templates, undo, save actions, sorting, attachment renaming, byte-preserving writes and the external-change check behave as they do interactively. Edits stay in memory until `save`. With no unsaved changes the server reloads a file changed on disk (for example by a running TUI); when both sides have changes, `save` refuses unless `force: true` (the disk version is backed up to `.bib.bak`). `save` lists citation keys regenerated by save actions. Register with `claude mcp add bibtui -- /path/to/bibtui --mcp /path/to/refs.bib`. No new dependencies.
- **Shared import insertion**: adding an imported entry (template key, title case, URL/DOI cleanup, PDF link) is one function used by both the TUI and the MCP `import_entry` tool.

### 0.70.2

- **Fix: no period after a citation's DOI or URL**: an IEEEtranN citation (preview and yank) that ends with its DOI or URL link no longer has a period appended. Pasted into a document or browser, that period was often taken as part of the link and broke it. Citations without a link still end with a period.

### 0.70.1

- **Fix: a clipboard tool that fails at once reports its own error**: copying text with a helper that exits before reading it (for example `xclip` with no X display) could report "Broken pipe" instead of the helper's message, depending on timing. bibtui now waits for the helper and reports its exit status and error; a helper that exits successfully without reading all the text is reported too.
- **Tests fixed for CI**: three tests from 0.70.0 failed in CI. On Linux, the clipboard test above hit the broken-pipe race. On Windows, a test expected `/` in a path where Windows uses `\`. A DOI-lookup test raced with the background duplicate check on load. The v0.70.0 release workflow failed as a result and published no binaries.

### 0.70.0

- **Fix: every matching value is offered for completion**: value completion (for example `address`) took the 50 most used values first, alphabetically among equally used ones, and only then kept those matching what you typed. In a library with more than 50 different values for a field, a value used by a single entry, such as one just entered, could never complete. It only appeared once a second entry used it (for example after typing it again and restarting). The typed prefix is now applied first, so any matching value is offered, still at most 50 and most used first.
- **Re-importing a PDF no longer loads two whole PDFs into memory** (review Q02): to check whether a fresh download matched the PDF already saved under that name, both files were read completely, so a re-import at the default 100 MB limit could briefly use about 200 MB despite the streamed download. Files are now compared in 64 KiB chunks. Comparing two 100 MB PDFs raised peak memory by about 0.2 MB instead of 100 MB (measured in a release build).
- **The terminal is always restored on exit** (review Q01): if turning on one of the TUI's terminal modes failed (for example the alternate screen on an unusual terminal), bibtui exited with raw mode still on. Restoring stopped at its first failure, and a panic in a background thread (an import or duplicate scan) restored the terminal while the TUI kept running, garbling the screen. Each mode bibtui turns on is now undone in reverse on any exit, every step is attempted even if one fails, and the event loop's error is still the one reported. A background-thread panic leaves the screen alone; the UI already reports that task as failed, and the panic message is printed after exit.
- **`@String` definitions and `#` concatenation are resolved** (review N16): `@String` definitions were kept but never used, so `journal = nse` showed, searched and exported as `nse`, and concatenation added a space between parts (`{pre} # {fix}` became `pre fix`). Values are now resolved as reference BibTeX does (checked against BibTeX with a new fixture). Names are matched without case, and a later definition applies from there on. Definitions can use earlier ones, numbers are literal, and parts join exactly. The file keeps the expression: an unchanged field is written back as it was, even when its entry is edited, rekeyed or sorted. Save actions skip such fields, so escaping `&` no longer turns `publisher = amp` into a literal copy. Editing the value replaces the expression. Deliberate differences, each reported by `:warnings` where it applies: an undefined name keeps its name rather than becoming empty, since names defined in another file are common. A name used above its definition is resolved with a warning, and `@String{a = a # {x}}` extends the earlier `a`. Built-in months stay `apr`, and whitespace is kept as written. The startup status line counts these problems. `crossref` inheritance is not included.
- **Common BibTeX syntax is read, and parse warnings stay available** (review N10): `@Misc(A, title={Title})` (parentheses instead of braces, which BibTeX accepts for entries, `@String` and `@Preamble`) became unexplained passthrough text. A line break after `=` skipped the whole entry with a warning. Both now load. Line breaks are also accepted before `=`, around `#` and before a comma, and a `"` inside braces in a quoted value (`"The {"}Word{"}"`) no longer ends it. After a malformed item, reading resumes at the next line starting with `@`, indented or not, instead of swallowing indented entries. An `@Type` at the start of a line with no `{` or `(` is reported, while a mid-line `@` such as an email address stays ordinary text. The new `:warnings` command lists every problem with its line after the startup message is gone. The production library parses to the same 551 entries and values as before.
- **Faster duplicate detection that no longer blocks opening a library** (review N15): the duplicate check compared every pair of entries (50 million at 10,000 entries) and ran before the screen appeared, as `U` did while the UI froze. It now compares only plausible pairs, without missing a match: entries that share a DOI, ISBN, eprint or URL, and titles that could be within the similarity threshold, found through a deletion-variant index for short titles and a segment index (each title cut into one more piece than its allowed edits, at least one of which must appear nearly in place in a match) for longer ones; entries that both have DOIs are never compared by title. On a 20,000-entry library (release build), a scan takes 0.1–0.5 s instead of 1.2–36 s, and opening the library takes about 50–90 ms instead of up to 36 s. The load check and `U` run in the background. The library opens immediately, and the count appears when ready. It is dropped if you change the library first. `U` shows "Looking for duplicates…" and opens the list when done, without interrupting an open editor or dialog. `Esc` cancels it, and a change to the library restarts it. `examples/dedup_bench.rs` benchmarks 1k–20k entries across five kinds of library.
- **Fix: duplicate clusters never contain entries marked "not duplicates"** (review N12): marking A and C as not duplicates suppressed only their direct match, so a third entry B matching both chained them back into one cluster, and the review offered to merge all three; B could likewise bridge two entries with different DOIs. Matches are now joined into clusters strongest first (DOI, eprint, ISBN, URL, then title similarity), and a join is refused if any two entries of the result were marked not duplicates or are evidently different works (different DOIs, ISBNs, eprints, editions, volumes, numbers, or chapters of one book). In the example, A and B form the cluster, and the review lists `C ~ B (same DOI) — kept apart: A and C are marked not duplicates` beneath it; C is not part of the merge.
- **Fix: "not duplicates" decisions survive citation-key changes** (review N11): the marks are stored as sets of citation keys, but renaming keys updated only entries and `crossref`s, so marking A and B as not duplicates and then regenerating their keys (by default this happens on every save) brought the cluster back. Regenerating one key, all keys, or keys at save time, and renaming a merge survivor, now rewrite the marks from the same old-to-new key mapping as `crossref`s (a key swap moves each reference once), in the same undo step. Keys retired by a merge are replaced by the surviving key; a mark whose entries are merged into one is dropped. Marks on deleted entries are kept so undoing the deletion restores them.
- **Fix: metadata DOI lookup checks that Crossref found the same work** (review N09): `w` on an entry without a DOI took Crossref's highest-scored result, so an unrelated work (in the review's test, a different title, author and year with a score of 0.01) was assigned as the entry's DOI. Each result is now compared with the entry. A DOI is assigned without asking only when exactly one work has the same title (ignoring case, punctuation, LaTeX markup and subtitles; at least 90% similar, the duplicate detector's default) and the same first author or year, and neither contradicts the entry; Crossref's score only orders the results. Several equally good matches (such as two editions of a book when the entry has no year) or only weak ones (a matching title by a different author, or a title with nothing to confirm it) open a picker with "None of these"; choosing one rechecks that the entry has not changed. With no credible match the lookup fails, names the closest result, and changes nothing. DOIs you import or type yourself are unaffected.
- **Opening files and links on Windows, and opener errors everywhere** (review N14): `o` and `w` ran `xdg-open` on Windows, which does not exist there, so nothing opened. Windows now opens files and URLs through `ShellExecuteW`, as Explorer does. On every platform the opener's failures are reported (for example macOS's "file does not exist" or "no application" and Windows' "no application is associated with this file type") instead of "Opening …"; a missing `xdg-open` is named with the package to install, and the opener's output no longer writes over the screen. Paths and URLs are passed as one argument, never through a shell.
- **Wayland text clipboard, and empty-clipboard paste on Linux** (review N14): yanking and pasting text used only `xclip`/`xsel`, so they failed on Wayland sessions without XWayland; `wl-copy`/`wl-paste` are now tried first when `WAYLAND_DISPLAY` is set. Pasting with nothing on the clipboard pastes nothing again on Linux, instead of reporting the error `xclip` or `wl-paste` exits with.
- **Fix: a late DOI lookup can no longer overwrite newer data** (review N07): the metadata DOI lookup (`w` on an entry without a DOI or URL) remembered only the citation key, so an answer that arrived after you typed a DOI yourself replaced it, and an answer for a deleted entry still recorded undo steps and reported "Found DOI". A lookup now records the entry's title, author, year, DOI and URL, and its answer is applied only if the entry under the same key still has exactly those values. Otherwise (edited, renamed or deleted, or the key now belongs to a different entry) nothing changes, and the status line says why and shows the DOI that was found. When a lookup sets both a DOI and a URL, one undo reverts both.
- **Fix: finished imports no longer hijack what you are doing** (review N08): an import that completed while a field editor was open switched to the imported entry's detail view and abandoned the draft; a failed import replaced an open dialog or prompt (for example a delete confirmation or an export path) with its error. Finished imports and DOI lookups now wait until you are back in the entry list or a detail view with nothing open, then open the imported entry, offer a duplicate merge, or show the error, as before. A second import or lookup is refused while one is still waiting.
- **Windows clipboard support** (review N14): yanking (`yy`), pasting in the field editor (`p`) and copying import errors reported "Clipboard not supported on this platform" on Windows, although Windows builds are released. They now use the Win32 clipboard directly: text as Unicode, so accented and non-Latin text survives, and yanked attachments as a file list (as Explorer's Copy does), so they paste into a mail or folder as files. Pasting with no text on the clipboard yields nothing rather than an error. On macOS and Linux, a clipboard tool that fails (for example `xclip` with no X display) is now reported with its error message instead of counting as a successful copy or an empty paste; only a missing tool falls through to the next one (`xclip`, then `xsel`).
- **Fix: filename sync never moves a file another entry uses** (review N06): saving refused shared-attachment renames, but `F` (single-entry and bulk) did not check, so syncing A moved a PDF that B also referenced and left B pointing at a missing file. Save, both forms of `F`, and their previews now plan renames the same way, using the library-wide ownership check from N05 (symlinks and hard links count as the same file): a shared file keeps its name, and the status line names it and the other entries that use it. Other files are still renamed. A shared attachment also no longer makes the whole save fail when `sync_filenames` is on; it is skipped and reported, like a missing file.
- **Fix: deleting an entry no longer deletes a file other entries use** (review N05): when entries A and B both attached `shared.pdf`, deleting A "with its file" removed the PDF out from under B, without saying B used it, and a file that failed to delete was silently ignored while the status reported success. `dd` now checks every attachment against the whole library (the same file reached through a symlink, hard link or different relative path counts as the same file). Files another entry uses are listed unchecked, with the entries that use them, so they are kept unless you deliberately check them. The dialog says deleted files are permanent and undo restores only the entry; the status line counts the files deleted and names any that could not be deleted.
- **Fix: edits that would corrupt the file are refused instead of "saved"** (review N03): a field value such as `Unclosed {` was accepted, written, and reported as saved, but the entry then failed to parse on reload. Confirming a field edit now refuses unbalanced braces and a trailing unescaped backslash (escaped braces such as `\{` are fine), and refuses new field names containing anything but letters, digits, `_` and `-`; the editor stays open with the draft. New field names are lowercased, as the parser reads them. As a backstop for changes made outside the editor, every save parses its output back before writing and refuses, with the entry and field named and nothing written, if any entry would be missing, gain or lose a field, or reload with a different value. Malformed text that bibtui already preserves verbatim is unaffected.
- **Fix: exports can no longer overwrite the open library** (review N02): `:export-json`, `:export-ris` and settings export (`E`, `:settings-export yaml`) wrote straight to the given path, so exporting to the `.bib` path replaced the library with JSON, bypassing the backup and save checks, and a failed write could truncate an earlier export. A destination that is the open bibliography, including through a symlink, hard link or (for a new library) its not-yet-created path, is now refused. Replacing any other existing file asks first. Exports go to a temporary file beside the destination that is then renamed into place: a failure leaves the previous file untouched, and a file that appears at a new destination after it was chosen is not overwritten.
- **Fix: corporate authors survive normalization, export and citation** (review N01): name lists were split on every ` and `, even inside braces, so the default name-normalization save action rewrote `{National Aeronautics and Space Administration}` as `{National Aeronautics and Administration}, Space` on any save, and CSL-JSON/RIS exported it as two broken people. Names are now split only on an `and` outside braces (any whitespace around it, including line breaks). A name that is one brace group is an organization: it is left unchanged by normalization, exported as a CSL-JSON `literal` name and a single RIS `AU`/`ED` line, shown whole in IEEE citations and the author column, used whole by citation-key author tokens, and compared whole by duplicate detection.
- **Fix: malformed theme colors no longer crash** (review N13): a color such as `#aéabc` (seven bytes, but not six hex digits) panicked at startup. Colors must now be `#rrggbb` (any case); an invalid one falls back to that color's default and is reported as a config warning at startup and after `:import`-ing settings, and the settings editor refuses it with a message instead of applying it.
- **Fix: duplicate-key repair no longer takes another entry's key** (review N04): when a file contains a duplicated key `A` and, later, an entry already named `A_dup2`, the duplicate used to be renamed to `A_dup2`, pushing the real `A_dup2` to `A_dup2_dup2` and silently retargeting any `crossref = {A_dup2}` to the wrong entry. Every key in the file is now reserved before repairs are assigned, so a duplicate gets the first `_dupN` suffix nobody owns and existing keys never move.

### 0.69.0

- **Help dialog sized to its content**: the `?` help popups (entry list and detail view) widen to show every key and description untruncated when the terminal allows, instead of capping at 100 columns. Each column's key field fits its widest key, so long commands such as `:import <doi/isbn/url>` no longer run into their descriptions, and descriptions within a column line up. In narrow terminals the columns share the space in proportion to their content and only descriptions are truncated.
- **Search matches highlighted in the entry list**: while a search is active, text in the visible columns that exactly matches the query (case-insensitively) is shown in the `search_match` theme color, including on the selected row. Highlighting is exact, not fuzzy: the query's plain words are highlighted only as the whole phrase (`variance reduction` never highlights `variance` or `reduction` alone), and each `field:` term is highlighted separately in that field's column only. Highlights clear when the search is cleared.

### 0.68.1

- **Security: rustls 0.23.46** (Dependabot #15, #16, #17, #18): updates the TLS library used for DOI/URL import from 0.23.38, fixing unbounded Brotli certificate decompression before authentication, a ServerHello that could downgrade later handshakes to a classical-only X25519 key share, TLS secrets exposed by session `Debug` formatting, and TLS 1.3 handshake messages accepted across encryption levels. Also updates rustls-webpki to 0.103.16.

### 0.68.0

- **Closing the entry editor focuses the edited entry** (#64): returning to the list now puts the cursor on the entry that was just open, scrolling it into view, including newly added or imported entries and entries that were renamed or re-sorted while editing. If the entry is hidden by the current search or group filter, the selection is unchanged.

### 0.67.0

- **New citation style: `slidefooter`** (#63): a terse author/venue/year format for presentation footers, selectable alongside IEEEtranN as `citation.style` or in the Citation section of `S` settings; used by the `Space` preview and the formatted `yy` yank. Authors are surnames (`A`, `A and B`, `A et al.`; editors marked `(ed.)`/`(eds.)`), followed by:
  - **Articles**: ISO 4 journal (the `journal_abbrev` field, else the built-in abbreviator with `save.journal_abbreviations` overrides) and `vol(no)`, e.g. `Smith et al., Phys. Rev. Lett. 12(3), 2020`
  - **Technical reports**: institution acronym and report number, e.g. `Sokolowsky and Kulesza, LANL LA-UR-24-28595, 2024`; without a number, the `type` and a short title
  - **Books**: short title (`shorttitle`, else the main title before any subtitle, cut after six words) and edition, e.g. `Knuth, The Art of Computer Programming, 3rd ed., 1997`
  - **Other types**: conference papers use the parenthesized conference acronym (`Proc. HEART`) or the ISO 4 booktitle; theses give degree and school acronym; chapters, collections, manuals, proceedings, unpublished and misc entries use the shortest retrievable title, `howpublished`, or DOI
- **Settings**: the citation style setting now lists every built-in style, and its description explains each

### 0.66.2

- **Tests: field editing**: 32 new app-level tests cover field edit/undo, the two-phase new-field flow (with month normalization), field and file-attachment add/edit/delete, title-casing, name normalization, every editor-confirmed prompt (exports, imports, new file, settings field groups and columns, groups), and the vim commands as dispatched by the app. `app/editing.rs` coverage rose from 39% to 94%
- **Tests: tab completion**: 13 new tests cover path completion (single match, no match, common prefix, forward/backward cycling, add-file ordering, `~` handling), field-name and month completions, and value common-prefix completion. `app/completions.rs` coverage rose from 67% to 96%; overall coverage is now 93.9%
- **CI coverage floor**: the `src/app/editing.rs` minimum in `coverage-baseline.json` is raised from 34% to 90% line coverage (measured 95.2%), so CI fails if the new editing tests are lost

### 0.66.1

- **Fix: tech report citations follow IEEEtranN** (#62): the citation preview and yanked citations now read `<institution> Tech. Rep. <number>` (e.g. `Los Alamos National Laboratory Tech. Rep. LA-UR-24-28595`) instead of `<institution>, Rep. <number>`. A `type` field replaces the `Tech. Rep.` label, and is shown even when there is no `number`

### 0.66.0

- **Find and merge duplicate entries**: `U` (or `:dups`) lists clusters of likely duplicates. Entries match on a shared DOI, ISBN (ISBN-10 and ISBN-13 compare equal), eprint, or URL, or on a similar title (similarity ≥ `duplicates.title_threshold`, default 0.9) with the same year and first-author surname. Different DOIs, ISBNs, eprints, editions, volumes, or report numbers mark two entries as distinct works, chapters that share a book's ISBN are not flagged, and URLs shared by many entries are ignored
- **Field-by-field merge view**: `Enter` on a cluster shows every field; identical values merge automatically and conflicts are picked with `h`/`l` or `1`–`9`. `Tab` changes which entry (and citation key) survives, `c` regenerates the key from the template, and `Enter` merges. Groups and attached files are combined, `crossref` fields pointing at removed keys are updated, and the whole merge is one undo step. A report lists the retired keys as `old → new`; `yy` copies it for updating `.tex` files
- **"Not duplicates" marks**: `x` in the review list records a cluster as distinct works so it is not reported again. Marks are undoable and saved in the `.bib` as `@Comment{jabref-meta: bibtuiNotDuplicates:…}`, one set of keys per line, which JabRef keeps
- **Checks on load and import**: opening a file reports how many possible duplicate clusters it has; importing a matching entry, or closing the detail view of one added with `a`, offers to merge, keep both (marking them not duplicates), or discard it
- **Config**: a `duplicates:` block (`title_threshold`, `require_same_year`, `require_same_author`, `check_on_load`, `check_on_import`), also editable in a new Duplicates section of the `S` settings screen
- **Startup**: the status line no longer says when library save settings override the YAML ones; those settings are still marked ◆ in Settings

### 0.65.1

- **Fix: yanked files now paste into Apple Mail and Outlook** (#61): on macOS, `yy` → Associated File(s) writes the same clipboard contents as Finder's Copy (file URL, file name as UTF-8 and UTF-16 text, and the file's icon) and attaches a security-scope token to each file, as Finder does. Sandboxed apps such as Mail and Outlook previously received the file URL but were denied access to the file, so nothing was attached
- **Tests**: an on-demand macOS test (`cargo test finder_layout -- --ignored`) checks the clipboard layout against Finder's; it is ignored by default because it overwrites the clipboard

### 0.65.0

- **Yank attached files** (#61): the `yy` picker gains **Associated File(s)**, which puts the entry's attached file(s) themselves on the clipboard (all of them when there are several), so they paste into an email as attachments or into a file manager as copies. Missing attachments are skipped and counted in the status message. macOS writes file URLs to the general pasteboard; Linux writes `text/uri-list` via `wl-copy` or `xclip`. `yank_format: file` copies the files directly without the picker
- **Picker hotkeys**: in the `yy` picker, `f` formatted citation, `b` BibTeX entry, `a` associated file(s), and `c` citation key pick and copy immediately; the key is highlighted in each label and listed on the dialog's bottom border. Arrow keys / `j`/`k` + Enter still work
- **New default order**: Formatted citation, BibTeX entry, Associated File(s), Citation key
- **Most-used first**: picks from the `yy` picker are counted and persisted (`$XDG_STATE_HOME/bibtui/usage.yaml` on Linux, `~/Library/Application Support/bibtui/usage.yaml` on macOS), and the picker lists the most frequently used choices first; ties keep the default order

### 0.64.1

- **Windows CI**: JabRef round-trip test fixtures are checked out byte for byte on every platform (`.gitattributes` disables line-ending conversion for them), so the byte-exact JabRef compatibility tests no longer fail on Windows runners

### 0.64.0

- **Rename groups from the group pane**: select a group and press `e` to edit its name in place (prompt pre-filled with the current name). Renaming a static group also renames it in the `groups` field of every member entry, replacing only the name so each field keeps its separators and spacing; renaming a keyword group changes only its name. The rename is one undoable step and keeps JabRef-only group details (color, icon, description)
- **Safe group names**: names containing `,`, `;`, or `\` (JabRef separators) are refused when adding or renaming, as are names another group already uses. Renaming is refused when another static group shares the name and entries are assigned to it, since those entries cannot be attributed to either group
- **Help**: `?` lists the group-pane keys in a new Groups section
- **Fix**: the group tree is written back in JabRef's exact layout (closing brace on its own line), so group edits no longer change the block differently from JabRef and undo restores the file byte for byte; files written by older versions are still read correctly
- **Revert citation preview width-cap**: the citation preview uses the pre-v0.61.6 behavior of fixed-width fraction capped at 90 columns

### 0.63.0

- **Library settings stored in the `.bib` file**: settings in a library now take precedence over the YAML config (built-in defaults < YAML < library), so a library behaves the same on every machine. JabRef-shared capabilities use JabRef's own metadata keys: citation-key templates as `keypattern_<type>`, entry order on save as `saveOrderConfig`, and save actions JabRef also has as `saveActions` (so JabRef applies them too). Everything else is stored as `@Comment{jabref-meta: bibtui.<setting>:<json>;}`, which JabRef keeps when it saves; verified with JabRef 5.15, which rewrites bibtui-written settings byte for byte
- **Existing JabRef `saveActions` and `saveOrderConfig` now take effect**: a library that already has them overrides the matching YAML settings, and bibtui says so at startup. JabRef's `all-text-fields[identity]` placeholder is ignored; configurations bibtui cannot represent are read as far as possible and never rewritten
- **Settings editor**: `◆` marks settings that come from the library. Editing one updates the library as an undoable edit saved with `:w`; editing any other setting changes the YAML layer. `B` writes settings into the library after previewing every metadata line to be added, changed, or removed
- **Commands**: `:settings-export bib`, `:settings-export yaml [path]`, and `:settings-clear-bib` (removes bibtui's keys, keeps JabRef's)
- **YAML export (`E`) writes only the YAML layer**, so library settings never leak into a global config; YAML import still lets library settings win
- **Fix**: JabRef's `\;` escaping is now undone in `keypattern_*` values

### 0.62.1

- **Windows saves**: the library is replaced with a POSIX-semantics rename, so saving works even while another program holds the `.bib` open with delete sharing
- **Attachment paths keep their separators**: renaming an attachment replaces only the file name in the stored path, so `PDF/old.pdf` becomes `PDF/Smith2020.pdf` on Windows too instead of `PDF\Smith2020.pdf`
- **`~` expansion** uses the native separator after the home directory and accepts `~\` on Windows
- **CI**: fixed Clippy failures in Linux-only clipboard code

### 0.62.0

- **Safer saving**: saves write an exclusive temporary file next to the library and rename it into place, keep the existing file's permissions, follow symlinks without replacing them, and leave in-memory state untouched when a write fails so the save can be retried. A failed `:w`/`:wq` keeps bibtui open
- **External changes detected**: if the `.bib` file changed on disk since it was loaded or last saved, `:w` is refused instead of overwriting it. New `:w!` / `:wq!` overwrite deliberately, first copying the external version to `.bib.bak` even when backups are disabled
- **Attachment renames on save follow the final citation keys**: the rename preview is built from the fully normalized, rekeyed library and confirming executes exactly that plan. Renames never overwrite an existing file (atomic no-replace rename on macOS/Linux, with fallbacks for filesystems without hard links), case-only renames work on case-insensitive filesystems, and completed renames are reversed if the save fails
- **Missing or remote attachments no longer block saving**: attachments missing from disk or stored as `https://` links are skipped and listed in the status line instead of failing the whole save
- **Undo fixes**: editing after undoing past a save now marks the library unsaved; undoing a deletion or key change after a save is persisted correctly; keys regenerated during save are one undo step; partial attachment-undo failures are all reported
- **Key changes update `crossref`** fields that reference the old key, in the same undo step. Rekeyed entries keep `@String` references and `#` concatenation in unchanged fields
- **Blank lines inside entries, comments, and `@String`/`@Preamble` blocks are preserved** on save; only blank lines between items are normalized
- **Search**: space-separated terms each take their own qualifier (`author:smith year:2020`), `"quoted phrases"` match exactly, and search combines with the selected group. Libraries over 500 entries search in a background thread with cached entry text; current results stay visible while searching
- **Sorting** is a consistent order: numeric for `year`, `volume`, `number`, and `pages`, text for everything else
- **Imports**: one HTTP client with connect/read/request timeouts and a metadata size cap, using the OS trust store via native TLS (rustls on musl). PDF downloads stream to a temporary file with a configurable size limit (`import.max_pdf_size_mb`, default 100) and a separate 10-minute limit; re-importing reuses an identical file or picks a `_2` name instead of failing. Imported attachment paths escape `:` and `;` correctly
- **Unicode crash fixes** in PDF and publisher-page DOI scanning and in path tab completion
- **Input**: key-release events are ignored and held-key repeats only apply to navigation and typing, so terminals that report releases no longer double-fire actions
- **Groups** with the same name in different subtrees filter independently
- **Performance**: bulk citation-key regeneration ~50× faster and frame rendering ~4.6× faster on a 20,000-entry library; saves copy the database fewer times
- **Quality**: CI tests on Linux, macOS, Windows, and the minimum Rust version (1.88), enforces rustfmt, Clippy, and coverage floors; formatting commits are listed in `.git-blame-ignore-revs`

### 0.61.9

- **Fix citekey help regex example**: the Settings citekey template reference showed `[auth][year:regex("^..",...)]`, where `...` was a placeholder rather than valid syntax, so typing it literally silently did nothing. It now shows the working `[auth][year:regex("^..","")]` → `Smith24`, and a test asserts the documented output

### 0.61.8

- **Dialog list navigation fixed**: `gg`, `G`, `Home`, `End`, `PageUp` and `PageDown` in list dialogs (e.g. Assign Groups) moved the underlying detail-view field instead of the dialog selection. They now move the dialog selection, and a single `g` waits for the second `g` instead of jumping immediately

### 0.61.7

- **Correctly format name suffixes in IEEEtranN citations** (#60): `Doe, III, John` rendered as "I. J. Doe" in the citation preview and spacebar-copy. Suffixes (Jr., Sr., II–VI) are now recognised in `Last, Suffix, First`, `Last, First, Suffix`, and `First Last Suffix` forms and rendered as "J. Doe, III"

### 0.61.6

- **Citekey editor uses the full terminal width** (#59): the field editor overlay was capped at 70 columns, truncating long citekey templates. It now spans the terminal width (minus a 2-column margin each side), as does the citekey template reference panel beneath it
- **Other popups no longer width-capped**: the citation preview, name disambiguation, and validate results popups now use the full terminal width instead of fixed fractions capped at 90–110 columns
- **Citekey help panel shows examples in full**: the example pattern column is sized to the longest pattern (shrinking only when needed so results like `→ SmithJonesWilliams2020` stay visible), the left column no longer takes a fixed half of the width, and the panel is tall enough to list all examples

### 0.61.5

- **Sorting no longer clears an active group filter** (#57). `:sort` re-sorted the entry list correctly, but its filter refresh only accounted for an active search query — with a group filter (and no search) it reset `filtered_indices` and silently showed every entry. `:sort` now re-applies the active group filter against the newly sorted list instead
- **Ad-hoc sort-column preview** (#57): sorting by a field that isn't one of the configured columns now shows that field's values in a temporary column on the right, with a ↑/↓ direction indicator in the header, so the sort is visually confirmable. It's derived fresh from the current sort state on every render, so it disappears on its own once the sort changes to a visible field or is cleared

### 0.61.4

- **Fix stale key labels in the Detail View `?` help panel**: "add field" was shown under `a` instead of `A`, "add file attachment" under `A` instead of `f`, and "normalize names" under `N` (actually bound to jump-to-previous-search-match) instead of `a`. The README's Detail view table already had these right; only the in-app help text had drifted

### 0.61.3

- **`t` in the entry Detail view changes the entry's type** (#58), e.g. Article → InProceedings. Opens a type picker pre-selected to the entry's current type; changing it re-categorises required/optional fields in the detail view and is undoable with `u`. This capability already existed as of 0.34.0 but was undocumented — added to the README's Detail view table and the in-app `?` help panel, and covered with new tests (type picker pre-selection, applying a change, no-op on re-selecting the same type, undo)

### 0.61.2

- **Delete dialog sizes itself to its content** (#56). The confirmation shown when deleting an entry was pinned to 40 columns no matter how wide the terminal was, clipping the attached filename in `Delete entry + {file}` and long citation keys in `Delete '{key}'?`. Both variants now grow to fit their widest row and their title, capped at the terminal width. The multi-file checkbox variant also accounts for its `Delete '{key}'` title, which it previously ignored in favour of filename width alone
- **Dialog sizing is now testable**: the width and height rules moved out of the `render_dialog` match arms into pure `dialog_width(kind, area_width)` and `dialog_height(kind, width, area_height)` functions, so terminal-size behaviour can be asserted without constructing a `Frame`
- **Long confirm messages wrap instead of being cut off**: when a message still exceeds the terminal after the dialog has grown, the box grows vertically rather than clipping at its fixed 5 rows. Rows too long for a list dialog get an ellipsis via the existing `truncate_to` instead of a mid-character clip
- **Dialog polish**: the entry-type picker no longer leaves two empty rows below its last option (height is options + borders), and the yes/no confirm message gets the single column of horizontal padding its width already reserved, instead of sitting flush against the border
- **25 new tests**: 11 sizing cases in `dialog.rs` (content growth for message/title/options, terminal-width cap, minimum widths, vertical growth on wrap, tiny-terminal underflow), 3 render assertions that the full filename and full citation key actually appear in the rendered buffer, and 11 covering previously untested `main_screen` render branches — search-filtered lists including stale out-of-range indices, the hidden-sidebar layout, search and command modes, and the field-editor, citation-preview, validate-results, name-disambiguation, and help overlays. `main_screen.rs` coverage rises from 65% to 100%

### 0.61.1

- **New `trim_whitespace` save action** strips leading/trailing whitespace from field values (`{University of Texas }` → `{University of Texas}`). Unlike the other text actions it applies to **every** field, not just the title/name lists, so padding on `doi`, `file`, `isbn`, and custom fields is cleaned too. It runs last in the pipeline so it also removes padding the earlier actions leave behind (e.g. `latex_cleanup` collapsing the `"  "` of `"  Foo"` to a single leading space). Only the ends are touched — a wrapped multi-line value keeps its internal newlines and indentation. Enabled by default; disable with `save_action_trim_whitespace: false` or the toggle in the `S` settings editor. The `v` validate dry-run attributes a change to `trim_whitespace` only when the rest of the pipeline left the field alone
- **15 new tests**: 8 unit cases for the trim itself (leading, trailing, both sides, tabs/newlines, internal whitespace preserved, all-whitespace → empty, idempotence), 5 app-level (padding stripped on save, disabled config preserves padding, validate labels, validate predictions matching what save writes, ordering against space collapsing, end-to-end write to disk), and 2 settings-screen regression tests pinning the positional Save Actions row indices so an item inserted earlier can no longer silently repoint a row

### 0.61.0

Structural cleanups and UX polish, completing the full-codebase review begun in 0.60.2.

- **Batch undo**: bulk name disambiguation and regenerate-all-citekeys revert with a single `u` instead of one field or key at a time
- **Bare paths accepted in the `file` field** (`file = {paper.pdf}`), not just JabRef's `desc:path:TYPE` format
- **Deleting a group offers to strip its name from member entries** (undoable as one step); declining keeps the old leave-in-place behavior
- **Same-named groups in different subtrees** now filter correctly: sidebar selection resolves by tree path instead of first name match
- **JabRef 5 group metadata preserved**: color/icon/description fields and unknown group types (e.g. `SearchGroup`) round-trip verbatim instead of being dropped on any group edit
- **Imported DOIs keep their exact form**: URL cleanup (trailing-slash trim) applies to `url` only
- **Validate-results scrolling uses the real viewport height** instead of a hardcoded 24 rows
- **Validate and save share one pipeline**: the Validate popup's predictions now exactly match what a save produces, by construction
- **Numeric-aware sorting**: `year`, `volume`, `number`, and `pages` sort numerically ("9" before "10"; page ranges by leading number)
- **Panic hook restores the terminal**, so a crash no longer leaves the shell in raw mode on the alternate screen
- **Background DOI/import fetches no longer redraw the UI ~10×/s** while pending
- **Refactors**: `confirm_edit` if-chain converted to a match with per-action methods; name disambiguation extracted to its own module; duplicated helpers (entry-key lookup, entry-type list, rename planning) consolidated
- **Test suite grows to 1,556 tests**; clippy remains warning-free

### 0.60.3

Correctness fixes with smaller blast radius, continuing the full-codebase review.

- **`#` concatenation and `@String` references survive edits**: re-serializing a dirty entry reuses original source text for unchanged fields, so `journal = ieee_tps # {, Part B}` is no longer flattened by an unrelated field edit
- **`@String` and `@Preamble` items round-trip byte-perfectly** (case and spacing preserved); `@String` with a missing `=` now errors instead of silently mis-parsing
- **Malformed entries no longer abort loading**: the parser skips to the next `@`-item, preserves the bad span byte-for-byte, and reports a warning in the status bar
- **Duplicate citation keys are uniquified at load** (`_dup2`, …) instead of silently dropping earlier copies; the startup warning reports the renames
- **Saves are atomic**: written to a temp file and renamed into place, so a crash or full disk mid-save cannot truncate the library
- **`field_order` defaults to `jabref`** so a default-config save no longer rewrites the whole file; unrecognized `field_order`/`entry_sort_order` config values now produce startup warnings; the example config's `alpha` typo corrected to `alphabetical`
- **`:q` with unsaved changes opens a confirm dialog**; a dialog confirm with no pending action can no longer quit the app
- **Normalization edge cases**: escaped `\$` no longer flips math-mode underscore escaping, page normalization only converts simple ranges (and handles en dashes) instead of every hyphen, blank-line collapsing is CRLF-aware
- **`cleanup_url` documentation corrected** to match its behavior (trims a trailing slash; percent-encoding preserved)

### 0.60.2

Data-loss and data-corruption fixes from a full-codebase review.

- **Filename sync no longer overwrites existing files**: renaming attachments to match citation keys skips (and reports) targets that already exist instead of silently replacing them
- **Author-name normalization no longer corrupts names**: "von" particles attach to the last name (`van Rossum, Guido`), names with suffixes (`Jr.`, `III`) are left untouched instead of mangled, and brace-protected corporate names (`{U.S. Department of Energy}`) pass through unchanged
- **`file` field round-trips safely**: `:`, `;`, and `\` in descriptions and paths are escaped on write and unescaped on read
- **Add/Duplicate Entry no longer overwrite existing entries** on key collision: colliding keys get a numeric suffix (`New_Article_2`, `key_copy_2`)
- **`~/path` values now work** for the config `bib_file` and CLI argument

### 0.60.1

- **Fix titlecase skipping the first and last words of brace-wrapped fields**: a value enclosed in a single balanced brace pair (e.g. created by pasting into an empty field, which pre-fills protective braces) is now unwrapped, titlecased, and re-wrapped — previously the tokens carrying the outer braces (`{Discrimination`, `alanine}`) were mistaken for case-protected words and passed through unchanged. Interior protection groups (`{Monte Carlo}`), adjacent groups (`{MCNP} and {OpenMC}`), double wrapping, and unbalanced braces all keep their previous behavior
- **5 new tests** for the outer-brace unwrap (full wrap, inner protected group, recursive double wrap, adjacent-groups non-trigger, unbalanced fallback)

### 0.60.0

- **Opening a nonexistent .bib path now starts a blank library** instead of erroring: the status bar shows "New file: <path> (created on first save)" and the file is written on first save — works for both the CLI argument and the config-default path
- **Multi-line paste is now handled correctly**: bracketed paste is enabled, so pasting a multi-line string (e.g. a title copied from a PDF) arrives as a single event with newlines collapsed into single spaces — previously the first newline acted as Enter, confirming the edit with only part of the string. Pastes route to the active input (field editor, search, detail search, or command palette); the field editor's `p` clipboard paste applies the same newline collapsing
- **13 new tests**: blank-library open + save-creates-file; paste into Insert/Normal editor modes, search, and command palette; paste ignored in Normal mode; multi-line clipboard `p`; `collapse_newlines` unit cases (CRLF, bare CR, blank-line trimming, no-newline passthrough)

### 0.59.0

Full-codebase review release: correctness fixes, a large module refactor, testability abstractions, and expanded coverage.

- **Fix save corruption with `entry_sort_order: none`**: `sync_dirty_entries` left `raw_index` stale across saves — *add → save → edit → save* inserted a duplicate entry instead of updating in place, and *delete → save → delete → save* removed the wrong entry. The sync now runs in four phases (in-place updates, removals, insertions, then an unconditional `raw_index` rebuild). The default `citation_key` sort order masked the bug
- **Fix `duplicate_entry()` overwriting the original on save**: the copy shared the original's `raw_index`, so saving after duplicating replaced the original entry on disk; the copy now gets its own raw slot
- **Parser: stray `@` in inter-entry text no longer aborts loading**: a comment line like `% maintained by jane@example.org` previously failed the whole file; such text is now passed through byte-perfectly. Genuinely malformed entries (unterminated braces) still error
- **Duplicate citation keys are now detected**: recorded in `Database::duplicate_keys` and surfaced as a status-bar warning on load (the raw file keeps both copies, as before)
- **Explicit `--config` path that doesn't exist now errors** instead of silently falling back to the implicit search paths
- **Search: URLs are no longer misparsed as field filters**: `https://...` in a query no longer triggers `field:query` syntax
- **Removed the only `unsafe` block** (`writer.rs` UTF-8 conversion) and a dead fallback branch in keyword-group filtering
- **Module split**: `app/mod.rs` (8,742 lines) split into `editing.rs`, `save.rs`, `groups.rs`, `import.rs`, `completions.rs`, and `tests.rs` (mod.rs now 2,483 lines); no behavior change
- **Testable clipboard/opener**: new `Clipboard` and `Opener` traits with system impls; `App` holds injectable boxed instances, so yank/open logic is now covered by 14 mock-based tests
- **`main.rs` cleanup**: now consumes the lib crate instead of re-declaring every module (the crate was compiled twice and every lib test ran twice); bib-path resolution extracted into a tested `resolve_bib_path()` and clap parsing covered by tests
- **Clippy clean**: `cargo clippy --all-targets -- -D warnings` passes (was ~75 warnings); `EntryType::from_str` renamed to `EntryType::parse`, dead `RawEntry`/`RawField` formatting fields removed, manual clamp patterns fixed
- **Expanded test coverage**: 1405 → 1461 tests; line coverage ~81 % → ~87 % — save pipeline (previously 0 executions), group management round-trips, import-result handling, `sync_filenames`, and ratatui `TestBackend` render smoke tests (`settings_screen.rs` 0 % → 98 %, `dialog.rs` 65 % → 98.6 %)

### 0.58.1

- **Dependency security update**: `openssl` 0.10.78 → 0.10.80, `openssl-sys` 0.9.114 → 0.9.116 — fixes three rust-openssl advisories: undefined behavior in `X509Ref::ocsp_responders` for certificates with non-UTF-8 OCSP URLs (High), heap buffer overflow when encrypting with AES key-wrap-with-padding (Moderate), and potential out-of-bounds write in `CipherCtxRef::cipher_update_inplace` for AES-KW-PAD ciphers (Moderate)

### 0.58.0

- **Expanded test coverage**: 80.11 % → 82.10 % regions (78.98 % → 81.09 % lines, 87.46 % → 89.69 % functions); 1296 → 1405 tests
- **field_editor.rs** 74.43 % → 88.10 %: 37 new tests covering vim 3-key delete sequences (`dt{c}`, `df{c}`, `dT{c}`, `dF{c}`), `dw`, `t{c}`/`T{c}` find-to-char, `p` put with cursor clamping, undo stack (capped at 50, Normal-mode clamping), Replace mode push/backspace/append semantics, and the `clamp_normal` / `is_word_char` / ghost-text helpers
- **entry_detail.rs** 73.49 % → 82.22 %: 12 new tests covering the in-detail search (`/`, `n`, `N`) — `push_search_char`, `search_backspace`, `clear_search`, case-insensitive matching, field-name vs field-value matches, and `next_match` / `prev_match` wrap-around
- **settings.rs** 74.14 % → 80.21 %: 23 new tests covering `format_width_spec` / `parse_width_spec` round-trips and error-defaulting paths, column add / delete / set, and `current_section`
- **app/mod.rs** 60.78 % → 62.65 %: 18 new tests covering `parse_field_header`, `sort_field_candidates`, `action_label_for_field` (all priority branches), `collect_group_names` (skips `AllEntries`, includes nested), and `find_group_node` / `find_group_node_mut` (path navigation)

### 0.57.0

- **Manual filename sync** (`F` key in entry list): new Quality action that previews all files that would be renamed to match their citation keys in a scrollable `old → new` dialog before applying — works regardless of the `sync_filenames` config setting; shows "already in sync" status when nothing needs renaming
- **4 new tests** covering the `SyncFilenames` action: force-bypass of config guard, no-file-fields status message, pending-file dialog appearance, and `compute_sync_renames(false)` config-disabled path

### 0.56.3

- **Fix citekey uniqueness logic**: `regen_citekey` (single `c` key) now resolves collisions before inserting — previously a generated key that matched an existing entry would silently overwrite it; `regen_all_citekeys` (`C` key and auto-regen on save) no longer bumps an entry like `Key_2` to `Key_3` when `Key` is taken — the current entry's own slot is correctly recognised as free during the suffix search
- **6 new tests**: `unique_citekey` free-base, current-key-counts-as-free, collision-gets-suffix, suffix-slot-is-current-key (the exact bug scenario), `regen_citekey` collision resolved with suffix, `regen_all_citekeys` preserves suffix without spurious bump

### 0.56.2

- **Settings description wrapping**: description box now sizes itself to the text (1–4 inner lines) so long descriptions are shown in full rather than clipped; continuation lines are indented by one space to stay visually flush with the first line
- **6 new tests** for the `wrap_text` helper (single line, wrap at width, prefix on every line, empty input, max-line cap, zero width)

### 0.56.1

- **Fix false "modified" indicator on `dirty` column**: default header was `" "` (space) while configs use `""` (empty string); the Settings column row now correctly shows unmodified when both are blank
- **Settings column default hint**: column rows now show `default: <width>` (matching the item-row style) instead of the static format hint; falls back to the format hint for user-added columns with no default

### 0.56.0

- **Richer default citekey templates**: all entry types now use field-aware templates matching the `bibtui.yaml` reference config — `article` includes journal abbreviation, author list, and pages; `book` appends a camel-cased short title; `techreport` includes institution abbreviation and report number; `inproceedings`/`proceedings` include booktitle abbreviation; `mastersthesis` → `MS-Thesis_…`, `phdthesis` → `PhD-Thesis_…`; `misc` encodes howpublished and title; multi-author tokens use `[authors2]` (first two names + EtAl when more)
- **Default column layout**: replaced the `journal` column with `citekey` (15 % width) to match the reference config

### 0.55.3

- **Expanded import-fetcher test coverage**: 8 new tests; `util/import/ans.rs` 86.98% → 90.05% (DC.Identifier meta-tag path, non-DOI value fall-through to href, candidate dedup); `util/import/pdf.rs` 83.58% → 92.34% (real PDF file with header/tail DOI extraction, non-PDF magic rejection, no-DOI-anywhere failure, `.PDF` extension acceptance); overall line coverage 79.61% → 79.71%

### 0.55.2

- **Remove unused dead code**: removed unused `make_entry` test helper in `src/util/export.rs` to eliminate compiler warning
- **Dependency update**: `openssl` 0.10.77 → 0.10.78, `openssl-sys` 0.9.113 → 0.9.114
- **Fix custom skill invocation**: moved `.claude/skills/commit.md` to `.claude/skills/commit/SKILL.md` so the `/commit` slash command is correctly recognized by Claude Code

### 0.55.1

- **Dependency security update**: `rustls-webpki` 0.103.12 → 0.103.13 (RUSTSEC-2026-0104 — reachable panic in certificate revocation list parsing via malformed CRL BIT STRING)
- **Fix Windows compiler warning**: `copy_to_clipboard` parameter `text` was unused on non-macOS/Linux targets; suppress with `let _ = text` in the unsupported-platform branch

### 0.55.0

- **Dependency security updates**: `rustls-webpki` 0.103.10 → 0.103.12 (fixes two name-constraints advisories: wildcard names and URI names accepted incorrectly); `rand` 0.8.5 → 0.8.6 and assorted other dependency updates via `cargo update`
- **Bug fixes found by testing**: popup dialogs (`CitationPreviewState`, `NameDisambigState`, `ValidateResultsState`) no longer panic on terminals narrower than the popup's minimum width — popup width is now clamped to the available terminal area (same fix applied to `help.rs` in 0.54.0)
- **Expanded test coverage**: 41 new tests; `citation_preview.rs` 0% → 100%, `validate_results.rs` 61% → 100%, `name_disambig.rs` 57% → 99%, `keybindings.rs` 92% → 99%, `export.rs` 90% → 97%; overall line coverage 77.1% → 79.6%
  - `citation_preview`: 9 tests for `estimate_wrapped_lines` edge cases + 4 render smoke-tests
  - `validate_results`: 4 render smoke-tests including scroll-clamping in render path
  - `name_disambig`: 5 render smoke-tests including preview overlay and scroll-to-focus
  - `keybindings`: all 23 named special keys, `ctrl-`/`shift-`/`alt-` prefixes, exhaustive `action_from_name` coverage, all 9 mode names via `build_user_bindings`, `None`-sentinel skip, unknown-mode skip
  - `export`: `csl_type`/`ris_type` for all remaining entry types, `parse_authors` single-word and empty, RIS editor lines, RIS single-page (no EP tag), CSL-JSON `booktitle` container, CSL-JSON editor, non-numeric year omits `issued`

### 0.54.0

- **Quality section in entry-list help**: `C` (regenerate all cite keys), `M` (name disambiguator), and `v` (validate) are now grouped under a dedicated **Quality** section in the `?` help overlay, separate from general navigation keys
- Fixed a latent bug: the help popup no longer panics when the terminal is smaller than the popup's minimum size — dimensions are clamped to the available area
- Expanded test coverage: 11 new tests for the help component (render smoke-tests, section/key content checks, tiny-terminal robustness, `build_column` edge cases, `HelpContext` clone); `help.rs` line coverage 0% → 98.87%; overall 76.32% → 77.09%

### 0.53.0

- **`F` key in detail view — sync filename to citation key**: renames the attached file(s) on disk so their stem matches the current citation key, updates the `file` field, and marks the entry dirty; works regardless of the `sync_filenames` config setting; supports undo (`u` reverts both the field value and the on-disk rename)
- Expanded test coverage: 6 new tests covering the no-detail, no-file, already-matches, disk-rename, absent-file, and undo paths; overall line coverage 75.73% → 76.32%

### 0.52.0

- **Context-sensitive help modal**: pressing `?` in the entry list shows entry-list navigation, command-palette, and citation-preview keys; pressing `?` from the detail view shows detail-view navigation and the full vim field-editor key reference (insert/replace modes, find/motion/delete operators); the dialog title reflects the active context
- Fixed an incorrect binding in the previous combined help (`a` was listed twice in the detail section; corrected to `N` for normalize names)

### 0.51.1

- **macOS signing identity configurable**: `APPLE_DEVELOPER_NAME` is now a separate repository secret used to construct the codesign identity string, replacing the previously hardcoded name

### 0.51.0

- **Signed macOS binaries**: release builds for macOS (Apple Silicon and Intel) are now code-signed with a Developer ID Application certificate and notarized with Apple's notary service; Gatekeeper will no longer block the binary on first launch

### 0.50.0

- **LaTeX symbol rendering**: `\textregistered` → ®, `\textcopyright` → ©, `\texttrademark` → ™ in all three LaTeX forms (braced, bare with `{}`, and bare); `\textsuperscript{\textregistered}` collapses to just ® (e.g., `MCNP\textsuperscript{\textregistered}` → `MCNP®`)
- **Escaped ampersand rendering**: `\&` now displays as `&` when LaTeX rendering is enabled
- Expanded test coverage: 1234 tests, ~76% line coverage

### 0.49.0

- **Name disambiguator** (`M` on main screen): scans all person-name fields (author, editor, translator, etc.) for similar names using normalized last-name + first-initial grouping and nucleo fuzzy matching, then presents clusters of likely-duplicate names in a scrollable overlay
- **Disambiguator merge workflow**: `Tab`/`Shift-Tab` to cycle the merge target within a cluster, `Enter` to apply all merges (replaces variant names with the selected canonical form across all entries, with full undo support)
- **Disambiguator preview** (`Space`): shows all entries associated with the currently selected name variant, with j/k scrolling; press `Space` or `Esc` to close the preview
- **Disambiguator remove** (`x`): removes the selected variant from a cluster to exclude incorrect matches; clusters with fewer than 2 remaining variants are auto-removed
- Center-scroll behavior in the disambiguator keeps the focused cluster vertically centered

### 0.48.0

- **Shift-Tab reverse cycling**: `Shift-Tab` now cycles backward through tab-completion candidates in field editors, path dialogs, and the `:sort` command palette
- **Smarter file-add autocomplete**: when adding a file attachment (`f`), Tab completion now sorts candidates with directories first, then files whose names do not match an existing citation key, then files that do — within each group, most recently modified files appear first
- **Paste sanitization**: pasting multi-line text into the field editor now converts newlines, tabs, and other control characters to spaces so the text flows into a single line

### 0.46.0

- **JabRef-compatible citation key patterns**: the `[token:modifier]` system now matches JabRef's documented behavior at https://docs.jabref.org/setup/citationkeypatterns; this is a **breaking change** — `[authN]` now means the first N characters of the first author's last name (was first N authors), and `[title]` now capitalizes all significant words and concatenates them (was first significant word only)
- **Three-level template precedence**: citation key patterns are resolved in order: (1) per-type patterns from JabRef metadata in the `.bib` file (`@Comment{jabref-meta: keypattern_article:...;}`), (2) default pattern from `.bib` metadata (`keypatterndefault`), (3) per-type patterns from YAML config, (4) hardcoded default `EntryType_[year]_[auth]`
- **New author tokens**: `[auth.etal]`, `[authEtAl]`, `[auth.auth.ea]`, `[authshort]`, `[authorLast]`, `[authForeIni]`, `[authorLastForeIni]`, `[authorIni]`, `[authIniN]`, `[authN_M]`, `[authorsN]` — all with editor fallback (use `[pureauth*]` variants to skip editor fallback)
- **Editor tokens**: `[edtr]`, `[editors]`, `[edtrN]`, `[edtrN_M]`, `[edtrshort]`, `[edtrForeIni]`, `[editorLast]`, `[editorIni]` — mirror auth tokens but read the `editor` field only
- **New field tokens**: `[entrytype]`, `[lastpage]`, `[pageprefix]`, `[keywordN]`, `[keywordsN]`, `[fulltitle]`, `[camelN]`, `[booktitle]`, `[volume]`, `[number]` (with `report-number` fallback), `[ALLCAPS]` raw field access
- **New modifiers**: `capitalize`, `titlecase`, `sentencecase`, `truncateN`, `(fallback text)` when value is empty
- **Expanded function words**: the skip list for title tokens now uses JabRef's full 50-word list (was 12 words)
- Expanded test coverage: 1193 tests, ~76% line coverage; `citekey.rs` at 97% line coverage

### 0.45.0

- **`\textsuperscript` and `\textsubscript` rendering**: when LaTeX rendering is enabled (`L`), `\textsuperscript{...}` and `\textsubscript{...}` are converted to Unicode superscript/subscript characters in all displayed fields (e.g. `8\textsuperscript{th}` → `8ᵗʰ`)
- **Fix `?` help in detail view**: the help overlay now renders correctly from the detail view; `CloseHelp` restores the previous input mode instead of always returning to Normal

### 0.44.0

- **`Esc` clears confirmed search filter**: after pressing `Enter` to lock search results, pressing `Esc` from the entry list now clears the search filter and restores the full list; a second `Esc` then resets the sort to the configured default as before
- **`:sort none` restores file order**: the special field name `none` skips sorting entirely and returns entries in the order they appear in the `.bib` file (IndexMap insertion order); any active search is re-evaluated against the new ordering so filtered indices stay consistent
- Any `:sort` command executed while a search filter is active now re-runs the search against the new `sorted_keys`, keeping filtered indices valid
- Expanded test coverage: 6 new tests; `app/mod.rs` line coverage 53% → 55%, overall 75.54% → 75.78%

### 0.42.0

- **Vim delete-to / find-to operators**: `t{c}` / `T{c}` move the cursor to just before/after the next/previous occurrence of `c`; `dt{c}` deletes from cursor to (not including) the next `c`; `df{c}` deletes through (including) the next `c`; `dT{c}` / `dF{c}` mirror these backward — all consistent with standard vim behaviour
- Three-key sequences are tracked via a new `second_last_key` field on `App`; non-character keys reset the chain; 3-key matches take priority over 2-key matches in the dispatch table
- `t` and `T` added to the pending-key set so they never fire as single keystrokes

### 0.41.0

- **ESC resets sort in Normal mode**: pressing `Esc` from the entry list restores the sort field and direction to whatever was configured at startup (i.e. the `display.default_sort` value); a status message confirms the reset

### 0.40.0

- **Vim Replace mode (`R`)**: pressing `R` in the field editor's Normal mode enters Replace mode, which overwrites characters in place rather than inserting; each overwritten character is individually reversible with `Backspace` (the original characters are stored on a per-replacement undo stack); `Esc` exits Replace mode and returns to Normal
- The field editor title bar now shows `— REPLACE` when in Replace mode (alongside the existing `— INSERT` indicator)

### 0.39.0

- **Normalize person-name fields** (`a` in detail view): the normalization command now applies to all person-name fields (`author`, `editor`, `editora`, `editorb`, `editorc`, `bookauthor`, `afterword`, `translator`) rather than `author` alone
- Renamed internal action `NormalizeAuthor` → `NormalizeNames`; the keybinding (`a` in detail mode) is unchanged

### 0.38.0

- **Empty `title` / `booktitle` pre-filled with `{}`**: opening an empty title or booktitle field now pre-populates it with `{}` and places the cursor inside the braces in Insert mode, so case-protection is applied automatically without extra keystrokes

### 0.37.0

- **Sort entries by citation key on save**: the `save.entry_sort_order` config option (default `citation_key`) controls the order of entries in the written `.bib` file; this keeps the file consistently ordered regardless of when entries were added or edited

### 0.36.0

- **INSERT mode indicator for blank fields and Add Field**: opening a field that has no existing text now starts directly in Insert mode (rather than Normal mode); the editor title bar shows `— INSERT` to indicate this; the Add Field name-entry step also shows `— INSERT` since it is always in Insert mode

### 0.35.1

- **`sync_filenames` applies to all entries**: previously only dirty (modified) entries had their attached files renamed on save; now all entries with a `file` field are processed on every save, keeping the database consistent regardless of whether the entry was edited in the current session

### 0.33.0

- **CSL-JSON and RIS export**: new `:export-json [path]` and `:export-ris [path]` commands (and bindable `ExportJson` / `ExportRis` actions) serialize all entries to Citation Style Language JSON or RIS format; path dialogs with `Tab` completion are shown when no path is given inline
- **Dirty-entry roundtrip integration test**: new test edits a field via the `Database` API, serializes with `serialize_entry`, rewrites `raw_file`, and verifies the changed field is present in the re-parsed output while all other bytes are identical
- **Expanded test fixtures**: `special_chars.bib` (accents, math, ampersands), `string_macros.bib` (`@String` macro definitions), `multi_file_a.bib` / `multi_file_b.bib` (two-file scenario with overlapping citekeys); 10 new fixture-based roundtrip tests
- **`FieldEditorState::render()`**: the free function `render_field_editor` has been moved into the `FieldEditorState` impl block; call sites updated to `editor_state.render(f, area, theme)`
- Expanded test coverage: 1014 tests, ~77% line coverage

### 0.32.0

- **User-configurable keybindings**: add a `keybindings:` section to `bibtui.yaml` to override or add key bindings on a per-mode basis; use `"None"` to intentionally unbind a built-in key; all action names are documented in `bibtui.yaml.example`
- **JabRef regex keyword group filtering**: keyword groups with `regex: true` in the JabRef `@Comment` block now use real `regex::Regex` matching; previously the flag was parsed but silently ignored
- **App module split**: `src/app.rs` (6 000+ lines) reorganized into `src/app/mod.rs` and `src/app/actions.rs`; no behavior change
- **Library panic fix**: the BibTeX parser no longer panics with `assert_eq!` on unexpected input; the bad byte position is returned as an `anyhow` error instead
- Expanded test coverage: 13 new tests for citekey modifiers, regex group filtering, and keybinding configuration

### 0.31.0

- **Symmetric centered-cursor scrolling in the field editor**: the text cursor now starts at the right edge of the field when editing a long value; pressing `←` moves the cursor left toward the visual centre, then the text scrolls while the cursor stays fixed at the midpoint; the same behaviour applies from the left edge when pressing `→`; this keeps context visible on both sides of the cursor at all times
- **Author initial spacing**: the `a` (normalize author) command now separates run-together initials — e.g. `G.H. Smith` → `Smith, G. H.`
- **Expanded test coverage**: 940 tests, ~77% line coverage; new tests cover `@Comment`/`@Preamble`/`@String` parsing, unterminated-content errors, concatenated field values, JabRef group edge cases (unknown type, no-colon lines, non-numeric depth, lowercase `@comment`), display/unclosed math, trailing script triggers, unclosed text commands, and all keybinding modes

### 0.30.0

- See 0.31.0 (0.30.0 and 0.31.0 were developed together and released as 0.31.0)

### 0.29.0

- **Incremental search in the entry detail view**: press `/` to open a search bar that filters field names and values in real time; matching fields are highlighted; `n` / `N` jump to the next / previous match; `Esc` clears the search (second `Esc` closes the detail view)
- **Keybinding changes in the entry detail view**: `a` now normalizes author names (was `N`); `A` adds a new field (was `a`); `f` adds a file attachment (was `A`)
- **`number` added as an optional field for Book entries**
- **Empty fields in the detail view are now blank** instead of showing a placeholder dot
- **`regex()` modifier requires quoted arguments**: citekey template regex modifiers now require double-quoted pattern and replacement strings, e.g. `[field:regex("\d+$", "")]`; backslash-escaped quotes within strings are supported
- **Citekey template syntax updated to `[token]` form**: all built-in defaults now use the JabRef-compatible `[token]` syntax; legacy `{token}` syntax is still accepted for backward compatibility
- Expanded test coverage (905 tests, ~76% line coverage)

### 0.28.0

- **Auto-regenerate citation key on field edit**: editing any field in the detail view now immediately regenerates the citation key from the configured template — no need to press `c` manually
- **Dirty-flag cleared on full revert**: if a field is edited and then restored to its original value, the entry is no longer marked as modified
- **Citation key sanitization**: generated citation keys now contain only alphanumeric characters, hyphens, periods, and underscores — tildes, apostrophes, colons, and other problematic characters are removed
- **Filename sanitization for sync-filenames**: when `save.sync_filenames` renames attached files to match the citation key, the filename passes through the same sanitizer so keys with special characters produce clean filenames
- **Settings cursor restored on reopen**: the settings view (`S`) remembers the cursor row and restores it the next time the screen is opened
- **Author column width reduced**: default author column is now 20% / max 20 characters (was 25% / 40)
- **ISBN normalization**: the `normalize_isbn` save action now produces properly hyphenated output using registration-agency range data (e.g. `9780374528379` → `978-0-374-52837-9`); ISBNs with invalid checksums are returned unchanged
- Expanded test coverage (905 tests)

### 0.27.0

- **Optional fields always visible in detail view**: all optional fields for an entry type are now shown in the detail view even when not yet populated, making it easy to fill them in without using the add-field dialog
- **New entry dialog shows optional fields**: creating a new entry now displays optional fields alongside required ones in the detail view immediately after creation
- **`type` field added to TechReport**: `type` is now an optional field for TechReport entries (e.g. "Technical Report", "NISTIR")
- **`doi` field added universally**: `doi` is now an optional field for all entry types that previously lacked it (Booklet, InBook, InCollection, Manual, MastersThesis, Misc, PhdThesis, Proceedings, TechReport, Unpublished)
- Expanded test coverage for TUI detail-view component (FileEntry paths, custom group dedup, move-selection edge cases)
