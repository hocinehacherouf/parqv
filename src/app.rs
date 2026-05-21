use anyhow::Result;
use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyModifiers};
use ratatui::backend::CrosstermBackend;
use ratatui::Terminal;
use std::collections::HashSet;
use std::io::Stdout;
use std::time::Duration;
use tokio::runtime::Runtime;

use crate::parquet_handler::{ParquetHandler, QueryResult, SchemaNode};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Schema,
    Data,
    Query,
}

impl Tab {
    pub fn next(self) -> Tab {
        match self {
            Tab::Schema => Tab::Data,
            Tab::Data => Tab::Query,
            Tab::Query => Tab::Schema,
        }
    }
    pub fn prev(self) -> Tab {
        match self {
            Tab::Schema => Tab::Query,
            Tab::Data => Tab::Schema,
            Tab::Query => Tab::Data,
        }
    }
}

pub struct App {
    pub tab: Tab,
    pub schema: SchemaNode,
    pub schema_view: SchemaView,
    pub data_view: DataView,
    pub query: QueryEditor,
    pub pending_run: bool,
    pub data: QueryResult,
    pub status: Option<String>,
    pub should_quit: bool,
    pub handler: ParquetHandler,
}

#[derive(Default)]
pub struct DataView {
    pub row_offset: usize,
    pub col_offset: usize,
}

#[derive(Default)]
pub struct QueryEditor {
    pub text: String,
    pub cursor: usize, // byte index into text
}

impl QueryEditor {
    pub fn insert_char(&mut self, c: char) {
        self.text.insert(self.cursor, c);
        self.cursor += c.len_utf8();
    }
    pub fn insert_newline(&mut self) {
        self.text.insert(self.cursor, '\n');
        self.cursor += 1;
    }
    pub fn backspace(&mut self) {
        if self.cursor == 0 {
            return;
        }
        let new = self.text[..self.cursor]
            .char_indices()
            .last()
            .map(|(i, _)| i)
            .unwrap_or(0);
        self.text.replace_range(new..self.cursor, "");
        self.cursor = new;
    }
    pub fn move_left(&mut self) {
        if self.cursor == 0 {
            return;
        }
        self.cursor = self.text[..self.cursor]
            .char_indices()
            .last()
            .map(|(i, _)| i)
            .unwrap_or(0);
    }
    pub fn move_right(&mut self) {
        if self.cursor >= self.text.len() {
            return;
        }
        let step = self.text[self.cursor..]
            .chars()
            .next()
            .map(|c| c.len_utf8())
            .unwrap_or(0);
        self.cursor += step;
    }
}

/// Flattened, navigable view over a SchemaNode tree.
#[derive(Default)]
pub struct SchemaView {
    pub cursor: usize,
    /// Indented label rows derived from the tree, recomputed when the
    /// `expanded` set changes.
    pub rows: Vec<SchemaRow>,
    /// Path keys (e.g. "root/person") of currently expanded branches.
    pub expanded: HashSet<String>,
}

#[derive(Debug, Clone)]
pub struct SchemaRow {
    pub depth: usize,
    pub path: String,  // unique key for expanded set
    pub label: String, // "name : DataType (nullable)" or branch label
    pub is_branch: bool,
    pub expanded: bool,
}

impl App {
    pub fn new(handler: ParquetHandler, data: QueryResult) -> Self {
        let schema = handler.schema_tree();
        let mut schema_view = SchemaView::default();
        schema_view.expanded.insert("root".to_string()); // top-level open by default
        rebuild_schema_rows(&schema, &mut schema_view);
        let data_view = DataView::default();
        let query = QueryEditor::default();
        Self {
            tab: Tab::Schema,
            schema,
            schema_view,
            data_view,
            query,
            pending_run: false,
            data,
            status: None,
            should_quit: false,
            handler,
        }
    }

    pub fn run(
        mut self,
        terminal: &mut Terminal<CrosstermBackend<Stdout>>,
        runtime: &Runtime,
    ) -> Result<()> {
        loop {
            terminal.draw(|f| crate::ui::draw(f, &self))?;
            if event::poll(Duration::from_millis(100))? {
                if let Event::Key(k) = event::read()? {
                    self.on_key(k);
                }
            }
            if self.pending_run {
                self.pending_run = false;
                self.status = None;
                let sql = self.query.text.clone();
                match runtime.block_on(self.handler.run_sql(&sql)) {
                    Ok(res) => {
                        self.data = res;
                        self.data_view = DataView::default();
                        self.tab = Tab::Data;
                    }
                    Err(e) => {
                        self.status = Some(format!("{e:#}"));
                    }
                }
            }
            if self.should_quit {
                break;
            }
        }
        Ok(())
    }

    pub fn on_key(&mut self, key: KeyEvent) {
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
            self.should_quit = true;
            return;
        }
        match key.code {
            KeyCode::Tab => {
                self.tab = self.tab.next();
                return;
            }
            KeyCode::BackTab => {
                self.tab = self.tab.prev();
                return;
            }
            _ => {}
        }

        match self.tab {
            Tab::Schema => {
                if matches!(key.code, KeyCode::Char('q') | KeyCode::Esc) {
                    self.should_quit = true;
                    return;
                }
                self.on_key_schema(key);
            }
            Tab::Data => {
                if matches!(key.code, KeyCode::Char('q') | KeyCode::Esc) {
                    self.should_quit = true;
                    return;
                }
                self.on_key_data(key);
            }
            Tab::Query => {
                // q/Esc are NOT quit here — they're editor input.
                self.on_key_query(key);
            }
        }
    }

    fn on_key_data(&mut self, key: KeyEvent) {
        let v = &mut self.data_view;
        match key.code {
            KeyCode::Down => {
                v.row_offset = v
                    .row_offset
                    .saturating_add(1)
                    .min(self.data.rows.len().saturating_sub(1))
            }
            KeyCode::Up => v.row_offset = v.row_offset.saturating_sub(1),
            KeyCode::PageDown => {
                v.row_offset = (v.row_offset + 10).min(self.data.rows.len().saturating_sub(1))
            }
            KeyCode::PageUp => v.row_offset = v.row_offset.saturating_sub(10),
            KeyCode::Right if v.col_offset + 1 < self.data.columns.len() => {
                v.col_offset += 1;
            }
            KeyCode::Left => v.col_offset = v.col_offset.saturating_sub(1),
            _ => {}
        }
    }

    fn on_key_query(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Char(c)
                if key.modifiers.contains(KeyModifiers::CONTROL) && (c == 's' || c == 'S') =>
            {
                self.pending_run = true;
            }
            KeyCode::Char(c) => self.query.insert_char(c),
            KeyCode::Enter => self.query.insert_newline(),
            KeyCode::Backspace => self.query.backspace(),
            KeyCode::Left => self.query.move_left(),
            KeyCode::Right => self.query.move_right(),
            KeyCode::Esc => { /* no-op in editor */ }
            _ => {}
        }
    }

    fn on_key_schema(&mut self, key: KeyEvent) {
        let v = &mut self.schema_view;
        match key.code {
            KeyCode::Down if v.cursor + 1 < v.rows.len() => {
                v.cursor += 1;
            }
            KeyCode::Up => {
                v.cursor = v.cursor.saturating_sub(1);
            }
            KeyCode::Right | KeyCode::Enter => {
                if let Some(row) = v.rows.get(v.cursor) {
                    if row.is_branch && !row.expanded {
                        v.expanded.insert(row.path.clone());
                        rebuild_schema_rows(&self.schema, v);
                    }
                }
            }
            KeyCode::Left => {
                if let Some(row) = v.rows.get(v.cursor) {
                    if row.is_branch && row.expanded {
                        v.expanded.remove(&row.path);
                        rebuild_schema_rows(&self.schema, v);
                    }
                }
            }
            _ => {}
        }
    }
}

fn rebuild_schema_rows(root: &SchemaNode, view: &mut SchemaView) {
    view.rows.clear();
    walk(root, 0, "".to_string(), view);
    if view.cursor >= view.rows.len() {
        view.cursor = view.rows.len().saturating_sub(1);
    }
}

fn walk(node: &SchemaNode, depth: usize, parent_path: String, view: &mut SchemaView) {
    match node {
        SchemaNode::Leaf {
            name,
            data_type,
            nullable,
        } => {
            let nul = if *nullable { " (nullable)" } else { "" };
            let label = format!("{name} : {data_type}{nul}");
            let path = if parent_path.is_empty() {
                name.clone()
            } else {
                format!("{parent_path}/{name}")
            };
            view.rows.push(SchemaRow {
                depth,
                path,
                label,
                is_branch: false,
                expanded: false,
            });
        }
        SchemaNode::Branch {
            name,
            kind,
            children,
        } => {
            let path = if parent_path.is_empty() {
                name.clone()
            } else {
                format!("{parent_path}/{name}")
            };
            let expanded = view.expanded.contains(&path);
            let kind_label = format!("{kind:?}");
            let marker = if expanded { "▾" } else { "▸" };
            let label = format!("{marker} {name} : {kind_label}");
            view.rows.push(SchemaRow {
                depth,
                path: path.clone(),
                label,
                is_branch: true,
                expanded,
            });
            if expanded {
                for c in children {
                    walk(c, depth + 1, path.clone(), view);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[allow(dead_code)]
    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    #[test]
    fn tab_cycles_forward_and_back() {
        assert_eq!(Tab::Schema.next(), Tab::Data);
        assert_eq!(Tab::Data.next(), Tab::Query);
        assert_eq!(Tab::Query.next(), Tab::Schema);
        assert_eq!(Tab::Schema.prev(), Tab::Query);
    }

    // App::on_key tests live in Task 7 once App::new no longer requires
    // a real ParquetHandler. Tab::next/prev coverage above is enough for v0.
}
