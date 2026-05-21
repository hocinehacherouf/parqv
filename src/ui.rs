use ratatui::{
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Paragraph, Tabs},
    Frame,
};

use crate::app::{App, Tab};

pub fn draw(f: &mut Frame, app: &App) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3), // tab bar
            Constraint::Min(0),    // body
            Constraint::Length(1), // status line
        ])
        .split(f.area());

    draw_tab_bar(f, chunks[0], app);
    draw_body(f, chunks[1], app);
    draw_status(f, chunks[2], app);
}

fn draw_tab_bar(f: &mut Frame, area: Rect, app: &App) {
    let titles = ["Schema", "Data", "Query"]
        .iter()
        .map(|t| Line::from(*t))
        .collect::<Vec<_>>();
    let selected = match app.tab {
        Tab::Schema => 0,
        Tab::Data => 1,
        Tab::Query => 2,
    };
    let tabs = Tabs::new(titles)
        .block(Block::default().borders(Borders::ALL).title("parqv"))
        .select(selected)
        .highlight_style(Style::default().add_modifier(Modifier::REVERSED));
    f.render_widget(tabs, area);
}

fn draw_body(f: &mut Frame, area: Rect, app: &App) {
    match app.tab {
        Tab::Schema => draw_schema(f, area, app),
        Tab::Data => draw_data(f, area, app),
        Tab::Query => draw_query(f, area, app),
    }
}

fn draw_schema(f: &mut Frame, area: Rect, app: &App) {
    use ratatui::widgets::{List, ListItem, ListState};

    let v = &app.schema_view;
    let items: Vec<ListItem> = v
        .rows
        .iter()
        .map(|r| {
            let pad = "  ".repeat(r.depth);
            ListItem::new(format!("{pad}{}", r.label))
        })
        .collect();

    let list = List::new(items)
        .block(Block::default().borders(Borders::ALL).title("Schema"))
        .highlight_style(Style::default().add_modifier(Modifier::REVERSED));

    let mut state = ListState::default();
    state.select(Some(v.cursor));
    f.render_stateful_widget(list, area, &mut state);
}

fn draw_data(f: &mut Frame, area: Rect, app: &App) {
    use ratatui::layout::Alignment;
    use ratatui::text::Line;
    use ratatui::widgets::{Cell, Row, Table};

    let v = &app.data_view;
    let cols_total = app.data.columns.len();
    let col_start = v.col_offset.min(cols_total.saturating_sub(1));

    let visible_cols: Vec<&crate::parquet_handler::ColMeta> =
        app.data.columns[col_start..].iter().collect();

    let header_cells: Vec<Cell> = visible_cols
        .iter()
        .map(|c| {
            let line =
                Line::from(format!("{}  ({})", c.name, c.data_type)).alignment(if c.right_align {
                    Alignment::Right
                } else {
                    Alignment::Left
                });
            Cell::from(line)
        })
        .collect();
    let header = Row::new(header_cells).style(Style::default().add_modifier(Modifier::BOLD));

    let body_rows: Vec<Row> = app
        .data
        .rows
        .iter()
        .skip(v.row_offset)
        .map(|row| {
            let cells: Vec<Cell> = row[col_start..]
                .iter()
                .enumerate()
                .map(|(i, val)| {
                    let meta = &visible_cols[i];
                    let line = Line::from(val.clone()).alignment(if meta.right_align {
                        Alignment::Right
                    } else {
                        Alignment::Left
                    });
                    Cell::from(line)
                })
                .collect();
            Row::new(cells)
        })
        .collect();

    let widths: Vec<Constraint> = visible_cols
        .iter()
        .map(|_| Constraint::Length(18))
        .collect();

    let footer = if app.data.truncated {
        format!("{} rows (truncated at LIMIT 1000)", app.data.rows.len())
    } else {
        format!("{} rows", app.data.rows.len())
    };

    let table = Table::new(body_rows, widths).header(header).block(
        Block::default()
            .borders(Borders::ALL)
            .title(format!("Data — {footer}")),
    );
    f.render_widget(table, area);
}

fn draw_query(f: &mut Frame, area: Rect, app: &App) {
    let body = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(3), Constraint::Length(1)])
        .split(area);

    let editor = Paragraph::new(app.query.text.clone()).block(
        Block::default()
            .borders(Borders::ALL)
            .title("SQL  (Ctrl-S to run)"),
    );
    f.render_widget(editor, body[0]);

    let hint = Paragraph::new("Table: t  •  Ctrl-S run  •  Enter newline");
    f.render_widget(hint, body[1]);

    // Crude cursor placement: count chars before cursor, project to (row, col).
    let upto = &app.query.text[..app.query.cursor];
    let mut row = 0u16;
    let mut col = 0u16;
    for ch in upto.chars() {
        if ch == '\n' {
            row += 1;
            col = 0;
        } else {
            col += 1;
        }
    }
    let inner_x = body[0].x + 1 + col;
    let inner_y = body[0].y + 1 + row;
    if inner_x < body[0].x + body[0].width && inner_y < body[0].y + body[0].height {
        f.set_cursor_position((inner_x, inner_y));
    }
}

fn draw_status(f: &mut Frame, area: Rect, app: &App) {
    let line = match &app.status {
        Some(msg) => Line::from(Span::styled(msg.clone(), Style::default().fg(Color::Red))),
        None => Line::from("q/Esc quit  •  Tab/Shift-Tab cycle  •  Ctrl-S run (Query tab)"),
    };
    f.render_widget(Paragraph::new(line), area);
}
