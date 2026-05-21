# parqv

A terminal UI for reading, browsing, and querying Apache Parquet files.

Built in Rust with [ratatui](https://github.com/ratatui-org/ratatui), [DataFusion](https://github.com/apache/datafusion), and [Arrow](https://github.com/apache/arrow-rs).

## Features

- **Schema tab** — nested tree of fields with expand/collapse for `Struct`, `List`, `LargeList`, `FixedSizeList`, `Map`
- **Data tab** — first 1 000 rows of the file, scrollable in both axes, numerics right-aligned, types in the header
- **Query tab** — write SQL against the file (registered as table `t`), `Ctrl-S` to run, results land in the Data tab
- Errors surface on a red status line; `Ctrl-C` quits from anywhere; terminal is restored even on panic

## Build

```bash
cargo build --release
./target/release/parqv path/to/file.parquet
```

The first compile pulls DataFusion + Arrow, which takes a few minutes.

## Usage

```
parqv <FILE>
```

Single required positional path. A file-browser popup is on the roadmap.

## Keybindings

| Key                   | Effect                                                |
|-----------------------|-------------------------------------------------------|
| `Tab` / `Shift-Tab`   | Cycle Schema → Data → Query                           |
| `q` / `Esc`           | Quit (Schema and Data tabs only)                      |
| `Ctrl-C`              | Quit from anywhere                                    |
| `↑` `↓` `PgUp` `PgDn` | Scroll the active tab                                 |
| `←` `→`               | Schema: collapse/expand. Data: horizontal scroll. Query: cursor. |
| `Enter`               | Schema: toggle expand. Query: newline.                |
| `Ctrl-S`              | Query tab: run the SQL                                |

## Example query

```sql
SELECT id, person.name AS pname, person.age AS page, tags
FROM t
ORDER BY id
```

The file is always registered as table `t`. Struct fields are accessed with dot notation; lists render via Arrow's display formatter (`[1, 2, 3]`).

## v0 limitations

Deliberately deferred — none of these required changing module boundaries to add later:

- Async query execution with a spinner (queries currently block the UI)
- File-browser popup; multi-file / `JOIN` support
- Query history (no persistence between runs)
- Export to CSV / Parquet
- Column-width auto-sizing from content
- SQL syntax highlighting
- Wide-character cursor placement in the SQL editor (CJK / emoji shift the cursor by one column per char)

## Development

```bash
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test
```

CI runs the same three gates on every push (see `.github/workflows/ci.yml`).

## License

See `LICENSE`.
