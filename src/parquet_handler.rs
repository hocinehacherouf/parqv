use std::path::Path;
use std::sync::Arc;

use anyhow::{Context, Result};
use arrow::datatypes::{DataType, Field, Schema};
use arrow::util::display::{ArrayFormatter, FormatOptions};
use datafusion::prelude::{ParquetReadOptions, SessionContext};

pub struct ParquetHandler {
    ctx: SessionContext,
    schema: Arc<Schema>,
}

impl std::fmt::Debug for ParquetHandler {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ParquetHandler")
            .field("schema", &self.schema)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum SchemaNode {
    Leaf {
        name: String,
        data_type: String,
        nullable: bool,
    },
    Branch {
        name: String,
        kind: BranchKind,
        children: Vec<SchemaNode>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BranchKind {
    Struct,
    List,
    LargeList,
    FixedSizeList,
    Map,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ColMeta {
    pub name: String,
    pub data_type: String,
    pub right_align: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct QueryResult {
    pub columns: Vec<ColMeta>,
    pub rows: Vec<Vec<String>>,
    pub truncated: bool,
}

impl ParquetHandler {
    pub async fn open(path: &Path) -> Result<Self> {
        let ctx = SessionContext::new();
        let path_str = path.to_str().context("parquet path is not valid UTF-8")?;

        ctx.register_parquet("t", path_str, ParquetReadOptions::default())
            .await
            .with_context(|| format!("failed to register parquet file at {path_str}"))?;

        // Pull schema once so schema_tree() doesn't need to be async.
        let df = ctx
            .table("t")
            .await
            .context("registered table 't' could not be resolved")?;
        let schema = Arc::new(df.schema().as_arrow().clone());

        Ok(Self { ctx, schema })
    }

    pub fn schema_tree(&self) -> SchemaNode {
        let children = self
            .schema
            .fields()
            .iter()
            .map(|f| field_to_node(f.as_ref()))
            .collect();
        SchemaNode::Branch {
            name: "root".to_string(),
            kind: BranchKind::Struct,
            children,
        }
    }

    pub async fn run_sql(&self, sql: &str) -> Result<QueryResult> {
        let df = self
            .ctx
            .sql(sql)
            .await
            .with_context(|| format!("planning SQL failed: {sql}"))?;

        let schema = df.schema().as_arrow().clone();
        let batches = df
            .collect()
            .await
            .with_context(|| format!("executing SQL failed: {sql}"))?;

        let columns = schema
            .fields()
            .iter()
            .map(|f| ColMeta {
                name: f.name().clone(),
                data_type: f.data_type().to_string(),
                right_align: is_right_aligned(f.data_type()),
            })
            .collect::<Vec<_>>();

        let total_rows: usize = batches.iter().map(|b| b.num_rows()).sum();
        let mut rows: Vec<Vec<String>> = Vec::with_capacity(total_rows);
        let opts = FormatOptions::default().with_display_error(true);

        for batch in &batches {
            let formatters: Vec<ArrayFormatter> = batch
                .columns()
                .iter()
                .map(|col| ArrayFormatter::try_new(col.as_ref(), &opts))
                .collect::<std::result::Result<_, _>>()
                .context("could not build Arrow formatter for column")?;

            for row_idx in 0..batch.num_rows() {
                let row = formatters
                    .iter()
                    .map(|f| f.value(row_idx).to_string())
                    .collect();
                rows.push(row);
            }
        }

        // Detect LIMIT-style truncation: when SQL contains a LIMIT and the
        // returned row count exactly matches it, mark as truncated. For the
        // hard-coded Data tab cap (LIMIT 1000) this is exactly what we want.
        let truncated = sql_limit(sql).map(|lim| rows.len() == lim).unwrap_or(false);

        Ok(QueryResult {
            columns,
            rows,
            truncated,
        })
    }
}

fn field_to_node(field: &Field) -> SchemaNode {
    match field.data_type() {
        DataType::Struct(fields) => SchemaNode::Branch {
            name: field.name().clone(),
            kind: BranchKind::Struct,
            children: fields.iter().map(|f| field_to_node(f.as_ref())).collect(),
        },
        DataType::List(child) => SchemaNode::Branch {
            name: field.name().clone(),
            kind: BranchKind::List,
            children: vec![field_to_node(child.as_ref())],
        },
        DataType::LargeList(child) => SchemaNode::Branch {
            name: field.name().clone(),
            kind: BranchKind::LargeList,
            children: vec![field_to_node(child.as_ref())],
        },
        DataType::FixedSizeList(child, _) => SchemaNode::Branch {
            name: field.name().clone(),
            kind: BranchKind::FixedSizeList,
            children: vec![field_to_node(child.as_ref())],
        },
        DataType::Map(child, _) => SchemaNode::Branch {
            name: field.name().clone(),
            kind: BranchKind::Map,
            children: vec![field_to_node(child.as_ref())],
        },
        other => SchemaNode::Leaf {
            name: field.name().clone(),
            data_type: other.to_string(),
            nullable: field.is_nullable(),
        },
    }
}

fn is_right_aligned(dt: &DataType) -> bool {
    use DataType::*;
    matches!(
        dt,
        Int8 | Int16
            | Int32
            | Int64
            | UInt8
            | UInt16
            | UInt32
            | UInt64
            | Float16
            | Float32
            | Float64
            | Decimal128(_, _)
            | Decimal256(_, _)
            | Date32
            | Date64
            | Time32(_)
            | Time64(_)
            | Timestamp(_, _)
            | Duration(_)
    )
}

/// Naive LIMIT extractor for the truncated flag. Looks for a trailing
/// `LIMIT N` (case-insensitive) in the SQL. Good enough for the v0 Data
/// tab's canned query; the Query tab will simply not set `truncated` for
/// SQL whose LIMIT isn't trailing — that's acceptable.
fn sql_limit(sql: &str) -> Option<usize> {
    let s = sql.trim().trim_end_matches(';').trim();
    let lower = s.to_ascii_lowercase();
    let idx = lower.rfind("limit ")?;
    let tail = &s[idx + "limit ".len()..];
    let n_str: String = tail.chars().take_while(|c| c.is_ascii_digit()).collect();
    n_str.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    use arrow::array::{ArrayRef, Int64Array, ListArray, RecordBatch, StringArray, StructArray};
    use arrow::buffer::OffsetBuffer;
    use arrow::datatypes::{DataType, Field, Fields, Schema};
    use datafusion::dataframe::DataFrameWriteOptions;
    use datafusion::prelude::SessionContext;
    use tempfile::TempDir;

    /// Builds a parquet file with three columns:
    ///   id:     Int64 NOT NULL
    ///   person: Struct<name: Utf8, age: Int64>  (nullable)
    ///   tags:   List<Int64>                     (nullable)
    /// Returns (tempdir, path). Drop the tempdir to clean up.
    async fn make_fixture_parquet() -> (TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("fixture.parquet");

        let id = Int64Array::from(vec![1, 2, 3]);

        let person_fields = Fields::from(vec![
            Field::new("name", DataType::Utf8, true),
            Field::new("age", DataType::Int64, true),
        ]);
        let person = StructArray::new(
            person_fields.clone(),
            vec![
                Arc::new(StringArray::from(vec![Some("a"), Some("b"), None])) as ArrayRef,
                Arc::new(Int64Array::from(vec![Some(10), Some(20), None])) as ArrayRef,
            ],
            None,
        );

        let tag_values = Int64Array::from(vec![1, 2, 3, 4, 5, 6]);
        let tag_offsets = OffsetBuffer::new(vec![0i32, 2, 4, 6].into());
        let tags = ListArray::new(
            Arc::new(Field::new("item", DataType::Int64, true)),
            tag_offsets,
            Arc::new(tag_values),
            None,
        );

        let schema = Arc::new(Schema::new(vec![
            Field::new("id", DataType::Int64, false),
            Field::new("person", DataType::Struct(person_fields), true),
            Field::new(
                "tags",
                DataType::List(Arc::new(Field::new("item", DataType::Int64, true))),
                true,
            ),
        ]));

        let batch =
            RecordBatch::try_new(schema, vec![Arc::new(id), Arc::new(person), Arc::new(tags)])
                .unwrap();

        let ctx = SessionContext::new();
        let df = ctx.read_batch(batch).unwrap();
        df.write_parquet(path.to_str().unwrap(), DataFrameWriteOptions::new(), None)
            .await
            .unwrap();

        (dir, path)
    }

    #[tokio::test]
    async fn open_succeeds_for_valid_file() {
        let (_dir, path) = make_fixture_parquet().await;
        let h = ParquetHandler::open(&path).await.unwrap();
        // schema_tree must not panic on a valid handler
        let _ = h.schema_tree();
    }

    #[tokio::test]
    async fn open_returns_error_for_missing_file() {
        let err = ParquetHandler::open(Path::new("/nonexistent/file.parquet"))
            .await
            .unwrap_err();
        let msg = format!("{err:#}");
        assert!(
            msg.contains("nonexistent")
                || msg.contains("No such file")
                || msg.contains("not found"),
            "error should mention the missing path: {msg}"
        );
    }

    #[tokio::test]
    async fn schema_tree_represents_nested_types() {
        let (_dir, path) = make_fixture_parquet().await;
        let h = ParquetHandler::open(&path).await.unwrap();

        let tree = h.schema_tree();
        let children = match tree {
            SchemaNode::Branch {
                kind: BranchKind::Struct,
                children,
                ..
            } => children,
            other => panic!("expected top-level Struct branch, got {other:?}"),
        };

        // id — leaf, not null
        let id = children
            .iter()
            .find(|c| matches!(c, SchemaNode::Leaf { name, .. } if name == "id"));
        match id {
            Some(SchemaNode::Leaf { nullable, .. }) => assert!(!nullable),
            _ => panic!("missing leaf 'id'"),
        }

        // person — Struct branch with two children
        let person = children
            .iter()
            .find(|c| matches!(c, SchemaNode::Branch { name, .. } if name == "person"));
        match person {
            Some(SchemaNode::Branch {
                kind: BranchKind::Struct,
                children,
                ..
            }) => {
                assert_eq!(children.len(), 2);
            }
            _ => panic!("expected 'person' as Struct branch"),
        }

        // tags — List branch with one child leaf
        let tags = children
            .iter()
            .find(|c| matches!(c, SchemaNode::Branch { name, .. } if name == "tags"));
        match tags {
            Some(SchemaNode::Branch {
                kind: BranchKind::List,
                children,
                ..
            }) => {
                assert_eq!(children.len(), 1);
                assert!(matches!(&children[0], SchemaNode::Leaf { .. }));
            }
            _ => panic!("expected 'tags' as List branch"),
        }
    }

    #[tokio::test]
    async fn run_sql_returns_columns_and_rows() {
        let (_dir, path) = make_fixture_parquet().await;
        let h = ParquetHandler::open(&path).await.unwrap();

        let res = h.run_sql("SELECT id FROM t ORDER BY id").await.unwrap();

        assert_eq!(res.columns.len(), 1);
        assert_eq!(res.columns[0].name, "id");
        assert!(res.columns[0].right_align, "Int64 should be right-aligned");
        assert_eq!(res.rows.len(), 3);
        assert_eq!(res.rows[0], vec!["1".to_string()]);
        assert_eq!(res.rows[2], vec!["3".to_string()]);
        assert!(!res.truncated);
    }

    #[tokio::test]
    async fn run_sql_marks_truncated_when_limit_hit() {
        let (_dir, path) = make_fixture_parquet().await;
        let h = ParquetHandler::open(&path).await.unwrap();

        // Fixture has 3 rows; LIMIT 2 should trigger truncated=true.
        let res = h
            .run_sql("SELECT id FROM t ORDER BY id LIMIT 2")
            .await
            .unwrap();
        assert_eq!(res.rows.len(), 2);
        assert!(
            res.truncated,
            "LIMIT that matches row count is treated as truncated"
        );
    }

    #[tokio::test]
    async fn run_sql_right_align_only_for_numeric_and_temporal() {
        let (_dir, path) = make_fixture_parquet().await;
        let h = ParquetHandler::open(&path).await.unwrap();

        let res = h
            .run_sql("SELECT person.name AS pname, id FROM t ORDER BY id")
            .await
            .unwrap();
        let pname = res.columns.iter().find(|c| c.name == "pname").unwrap();
        let id = res.columns.iter().find(|c| c.name == "id").unwrap();
        assert!(!pname.right_align, "Utf8 should be left-aligned");
        assert!(id.right_align, "Int64 should be right-aligned");
    }

    #[tokio::test]
    async fn run_sql_returns_error_for_bad_sql_and_remains_usable() {
        let (_dir, path) = make_fixture_parquet().await;
        let h = ParquetHandler::open(&path).await.unwrap();

        let err = h
            .run_sql("SELECT * FROM nonexistent_table")
            .await
            .unwrap_err();
        let msg = format!("{err:#}");
        assert!(
            msg.to_ascii_lowercase().contains("nonexistent_table")
                || msg.to_ascii_lowercase().contains("not found")
                || msg.to_ascii_lowercase().contains("table"),
            "error should mention the table or be a planning error: {msg}"
        );

        // Same handler must still serve a valid query.
        let ok = h
            .run_sql("SELECT id FROM t ORDER BY id LIMIT 1")
            .await
            .unwrap();
        assert_eq!(ok.rows.len(), 1);
    }
}
