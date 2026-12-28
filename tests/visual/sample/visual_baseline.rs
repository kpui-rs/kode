// @author kongweiguang
//! Visual baseline sample: strings, macros, types, comments, Chinese text, and Emoji.

use std::collections::BTreeMap;

/// A sample record for visual comparison containing Chinese text and Emoji.
#[derive(Clone, Debug, PartialEq)]
pub struct VisualRecord {
    pub id: u64,
    pub title: String,
    pub labels: Vec<String>,
    pub score: f64,
}

/// Macro: constructs a fixed record covering macro calls and string literals.
macro_rules! visual_record {
    ($id:expr, $title:expr, $score:expr) => {
        VisualRecord {
            id: $id,
            title: $title.to_string(),
            labels: vec![
                "visual".to_string(),
                "中文标签".to_string(),
                "🚀 发布".to_string(),
            ],
            score: $score,
        }
    };
}

/// Formats a title with Chinese punctuation and Emoji.
pub fn format_title(record: &VisualRecord) -> String {
    format!("{} · {} — {:.1} 分 ✨", record.id, record.title, record.score)
}

/// Builds a deterministic index to exercise generic types, closures, and strings.
pub fn build_index(records: &[VisualRecord]) -> BTreeMap<String, usize> {
    let mut index = BTreeMap::new();
    for (position, record) in records.iter().enumerate() {
        index.insert(format!("{}:{}", record.title, record.id), position);
    }
    index
}

/// Entry point that prints Chinese and Emoji sample text.
pub fn main() {
    let record = visual_record!(42, "视觉基线 / 样例工程", 98.5);
    let records = vec![record.clone()];
    let index = build_index(&records);
    println!("{}", format_title(&record));
    println!("你好，世界 👋 index={}", index.len());
    println!("标签: {}", record.labels.join(" | "));
}
