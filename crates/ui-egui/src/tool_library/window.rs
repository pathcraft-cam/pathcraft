//! What the tool library window shows (M2i.5), apart from how it is drawn
//! (`editors::library_ui`): the tree at its left (the libraries, the cutter kinds each holds
//! and the user's folders under a kind, with their counts), and the tools of the node
//! selected, searched and sorted, for the list in its middle.
//!
//! The window addresses a library by its [`LibraryView::name`], and the tree is built from a
//! list of views, so a second library is one more view and nothing here changes with it.

use crate::labels;
use serde_json::Value;
use std::cmp::Ordering;

/// The cutter kinds in the order the tree and the *Add* menu list them, with the words for
/// several of a kind.
pub const KINDS: [(&str, &str); 8] = [
    ("flat", "Flat end mills"),
    ("ball", "Ball end mills"),
    ("bull", "Bull-nose end mills"),
    ("vbit", "V-bits"),
    ("chamfer", "Chamfer mills"),
    ("engraver", "Engravers"),
    ("thread_mill", "Thread mills"),
    ("drill", "Drills"),
];

/// One library as the window shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct LibraryView {
    /// Its name: what the tree shows, what the window's actions address the library by, and
    /// what a job's `libraries` and a job tool's `library` hold; unique among the views.
    pub name: String,
    /// Its tools as `tools.load` and `tools.check` hand them out.
    pub tools: Vec<Value>,
}

/// A node of the tree: a library, a cutter kind in it, or a folder under that kind.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Node {
    pub library: String,
    pub kind: Option<String>,
    pub group: Option<String>,
}

impl Node {
    pub fn library(key: &str) -> Node {
        Node {
            library: key.to_owned(),
            kind: None,
            group: None,
        }
    }

    /// Whether `tool` of the library `key` lies under this node.
    pub fn holds(&self, key: &str, tool: &Value) -> bool {
        self.library == key
            && self.kind.as_deref().is_none_or(|k| kind_of(tool) == k)
            && self
                .group
                .as_deref()
                .is_none_or(|g| group_of(tool) == Some(g))
    }
}

/// A row of the tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeRow {
    pub node: Node,
    /// 0 for a library, 1 for a kind, 2 for a folder.
    pub depth: u8,
    pub text: String,
    /// The node with what it lies under, as its label and tooltip name it: "My tools, Flat
    /// end mills, roughing".
    pub path: String,
    /// The tools under the node.
    pub count: usize,
}

impl TreeRow {
    /// The row as it reads and as accessibility names it: "Flat end mills (5)".
    pub fn label(&self) -> String {
        format!("{} ({})", self.text, self.count)
    }
}

/// A library tool's cutter kind (`flat`, …), empty when it has none.
pub fn kind_of(tool: &Value) -> &str {
    tool["tool"]["cutter"]["kind"].as_str().unwrap_or_default()
}

/// A library tool's folder, if it is in one.
pub fn group_of(tool: &Value) -> Option<&str> {
    tool["group"].as_str().filter(|g| !g.is_empty())
}

/// A cutter kind in words, for one tool ("Flat end mill"); the kind itself when it has none.
pub fn kind_words(kind: &str) -> &str {
    labels::CUTTER.get(kind).unwrap_or(kind)
}

/// The tree: each library, under it the kinds it holds in [`KINDS`]' order (a kind without
/// words last, under its own name), and under a kind its folders by name.
pub fn tree(libraries: &[LibraryView]) -> Vec<TreeRow> {
    let mut rows = Vec::new();
    for lib in libraries {
        let node = Node::library(&lib.name);
        rows.push(TreeRow {
            node: node.clone(),
            depth: 0,
            text: lib.name.clone(),
            path: lib.name.clone(),
            count: lib.tools.len(),
        });
        let mut kinds: Vec<&str> = KINDS.iter().map(|(k, _)| *k).collect();
        let mut others: Vec<&str> = lib
            .tools
            .iter()
            .map(kind_of)
            .filter(|k| !kinds.contains(k))
            .collect();
        others.sort_unstable();
        others.dedup();
        kinds.extend(others);
        for kind in kinds {
            let of_kind: Vec<&Value> = lib.tools.iter().filter(|t| kind_of(t) == kind).collect();
            if of_kind.is_empty() {
                continue;
            }
            let text = KINDS
                .iter()
                .find(|(k, _)| *k == kind)
                .map_or(kind, |(_, words)| *words);
            rows.push(TreeRow {
                node: Node {
                    kind: Some(kind.to_owned()),
                    ..node.clone()
                },
                depth: 1,
                text: text.to_owned(),
                path: format!("{}, {text}", lib.name),
                count: of_kind.len(),
            });
            let mut groups: Vec<&str> = of_kind.iter().filter_map(|t| group_of(t)).collect();
            groups.sort_unstable();
            groups.dedup();
            for group in groups {
                rows.push(TreeRow {
                    node: Node {
                        kind: Some(kind.to_owned()),
                        group: Some(group.to_owned()),
                        ..node.clone()
                    },
                    depth: 2,
                    text: group.to_owned(),
                    path: format!("{}, {text}, {group}", lib.name),
                    count: of_kind
                        .iter()
                        .filter(|t| group_of(t) == Some(group))
                        .count(),
                });
            }
        }
    }
    rows
}

/// A column of the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Column {
    /// The tool's id.
    #[default]
    Name,
    Description,
    Kind,
    Diameter,
    /// The T number; a tool without one sorts last.
    Number,
}

impl Column {
    pub const ALL: [Column; 5] = [
        Column::Name,
        Column::Description,
        Column::Kind,
        Column::Diameter,
        Column::Number,
    ];

    /// The column's heading.
    pub fn text(self) -> &'static str {
        match self {
            Column::Name => "Name",
            Column::Description => "Description",
            Column::Kind => "Kind",
            Column::Diameter => "Ø",
            Column::Number => "T",
        }
    }
}

/// How the list is sorted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Sort {
    pub column: Column,
    pub descending: bool,
}

impl Sort {
    /// The sort after a click on `column`'s heading: by it, ascending, or reversed when the
    /// list is sorted by it already.
    pub fn clicked(self, column: Column) -> Sort {
        Sort {
            column,
            descending: self.column == column && !self.descending,
        }
    }
}

fn id_of(tool: &Value) -> &str {
    tool["id"].as_str().unwrap_or_default()
}

/// What a tool is sorted by, worked out once a tool (the comparator would lower-case the same
/// strings at every comparison): the column's text in lower case and as it is, or its number,
/// and the tool's id the same way, by which tools that tie stand.
struct SortKey {
    text: (String, String),
    number: Option<f64>,
    id: (String, String),
}

fn both(text: &str) -> (String, String) {
    (text.to_lowercase(), text.to_owned())
}

fn sort_key(tool: &Value, column: Column) -> SortKey {
    let text = match column {
        Column::Name => id_of(tool),
        Column::Description => tool["tool"]["name"].as_str().unwrap_or_default(),
        Column::Kind => kind_words(kind_of(tool)),
        Column::Diameter | Column::Number => "",
    };
    let number = match column {
        Column::Diameter => tool["tool"]["cutter"]["d"].as_f64().filter(|x| !x.is_nan()),
        // A T number is a u32 in the format: exact as an f64.
        Column::Number => tool["tool"]["number"].as_u64().map(|n| n as f64),
        Column::Name | Column::Description | Column::Kind => None,
    };
    SortKey {
        text: both(text),
        number,
        id: both(id_of(tool)),
    }
}

fn compare(a: &SortKey, b: &SortKey, sort: Sort) -> Ordering {
    let turned = |o: Ordering| if sort.descending { o.reverse() } else { o };
    let by = match sort.column {
        Column::Name | Column::Description | Column::Kind => turned(a.text.cmp(&b.text)),
        // A value that may be missing: the missing ones last, whichever way the rest is sorted.
        Column::Diameter | Column::Number => match (a.number, b.number) {
            (Some(x), Some(y)) => turned(x.total_cmp(&y)),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => Ordering::Equal,
        },
    };
    // Tools that tie stand by name, so the order is the same every time.
    by.then_with(|| a.id.cmp(&b.id))
}

/// Whether `tool` matches `search`: every word of it is in the tool's id, description, kind
/// in words, folder or notes, whatever the case. An empty search matches every tool.
pub fn matches(tool: &Value, search: &str) -> bool {
    let hay = [
        id_of(tool),
        tool["tool"]["name"].as_str().unwrap_or_default(),
        kind_words(kind_of(tool)),
        group_of(tool).unwrap_or_default(),
        tool["notes"].as_str().unwrap_or_default(),
    ]
    .join("\n")
    .to_lowercase();
    search
        .split_whitespace()
        .all(|word| hay.contains(&word.to_lowercase()))
}

/// The places in `library`'s tools of those under `node` that match `search`, sorted.
pub fn order(library: &LibraryView, node: &Node, search: &str, sort: Sort) -> Vec<usize> {
    let mut keyed: Vec<(SortKey, usize)> = library
        .tools
        .iter()
        .enumerate()
        .filter(|(_, t)| node.holds(&library.name, t) && matches(t, search))
        .map(|(i, t)| (sort_key(t, sort.column), i))
        .collect();
    keyed.sort_by(|a, b| compare(&a.0, &b.0, sort));
    keyed.into_iter().map(|(_, i)| i).collect()
}

/// The tools of `node` among the libraries that match `search`, sorted.
pub fn listed<'a>(
    libraries: &'a [LibraryView],
    node: &Node,
    search: &str,
    sort: Sort,
) -> Vec<&'a Value> {
    libraries
        .iter()
        .filter(|lib| lib.name == node.library)
        .flat_map(|lib| {
            order(lib, node, search, sort)
                .into_iter()
                .filter_map(|i| lib.tools.get(i))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn tool(id: &str, kind: &str, d: f64, number: Option<u64>, group: Option<&str>) -> Value {
        let mut t = json!({
            "id": id,
            "tool": { "name": format!("{d} mm {kind}"), "cutter": { "kind": kind, "d": d } },
        });
        if let Some(n) = number {
            t["tool"]["number"] = json!(n);
        }
        if let Some(g) = group {
            t["group"] = json!(g);
        }
        t
    }

    fn mine() -> LibraryView {
        LibraryView {
            name: "My tools".to_owned(),
            tools: vec![
                tool("flat6", "flat", 6.0, Some(1), Some("roughing")),
                tool("Flat3", "flat", 3.0, None, None),
                tool("ball6", "ball", 6.0, Some(3), None),
                tool("flat10", "flat", 10.0, Some(2), Some("roughing")),
                tool("v90", "vbit", 12.0, None, Some("signs")),
                tool("flat1", "flat", 1.0, Some(9), Some("finishing")),
            ],
        }
    }

    fn ids(tools: &[&Value]) -> Vec<String> {
        tools.iter().map(|t| id_of(t).to_owned()).collect()
    }

    #[test]
    fn the_tree_lists_libraries_kinds_and_folders_with_their_counts() {
        let second = LibraryView {
            name: "Shop".to_owned(),
            tools: vec![
                tool("e30", "engraver", 3.0, None, None),
                tool("odd", "drill", 3.0, None, None),
            ],
        };
        let rows: Vec<(u8, String)> = tree(&[mine(), second])
            .iter()
            .map(|r| (r.depth, r.label()))
            .collect();
        let row = |d: u8, s: &str| (d, s.to_owned());
        assert_eq!(
            rows,
            [
                row(0, "My tools (6)"),
                row(1, "Flat end mills (4)"),
                row(2, "finishing (1)"),
                row(2, "roughing (2)"),
                row(1, "Ball end mills (1)"),
                row(1, "V-bits (1)"),
                row(2, "signs (1)"),
                row(0, "Shop (2)"),
                row(1, "Engravers (1)"),
                // A kind this version has no words for is still listed.
                row(1, "drill (1)"),
            ]
        );
        // An empty library is a row of its own.
        let empty = LibraryView {
            name: "Empty".to_owned(),
            tools: vec![],
        };
        assert_eq!(
            tree(&[empty])
                .iter()
                .map(TreeRow::label)
                .collect::<Vec<_>>(),
            ["Empty (0)"]
        );
    }

    #[test]
    fn a_node_lists_its_own_tools_only() {
        let libs = [mine()];
        let all = Node::library("My tools");
        assert_eq!(listed(&libs, &all, "", Sort::default()).len(), 6);
        let flats = Node {
            kind: Some("flat".to_owned()),
            ..all.clone()
        };
        assert_eq!(
            ids(&listed(&libs, &flats, "", Sort::default())),
            ["flat1", "flat10", "Flat3", "flat6"]
        );
        let roughing = Node {
            group: Some("roughing".to_owned()),
            ..flats.clone()
        };
        assert_eq!(
            ids(&listed(&libs, &roughing, "", Sort::default())),
            ["flat10", "flat6"]
        );
        // Every row of the tree counts what its node lists.
        for row in tree(&libs) {
            assert_eq!(
                listed(&libs, &row.node, "", Sort::default()).len(),
                row.count,
                "{}",
                row.label()
            );
        }
        // Another library's node lists none of them.
        assert_eq!(
            listed(&libs, &Node::library("Shop"), "", Sort::default()).len(),
            0
        );
    }

    #[test]
    fn the_search_takes_every_word_in_any_case() {
        let libs = [mine()];
        let all = Node::library("My tools");
        let found = |s: &str| ids(&listed(&libs, &all, s, Sort::default()));
        assert_eq!(found("BALL"), ["ball6"]);
        assert_eq!(found("flat rough"), ["flat10", "flat6"]);
        assert_eq!(found("  6  "), ["ball6", "flat6"]);
        assert_eq!(found("v-bit"), ["v90"]);
        assert_eq!(found("signs"), ["v90"]);
        assert_eq!(found("nothing like it"), Vec::<String>::new());
        let mut noted = mine();
        noted.tools[1]["notes"] = json!("for the Brass plates");
        assert_eq!(
            ids(&listed(&[noted], &all, "brass", Sort::default())),
            ["Flat3"]
        );
    }

    #[test]
    fn every_column_sorts_both_ways_and_ties_stand_by_name() {
        let libs = [mine()];
        let all = Node::library("My tools");
        let sorted = |column: Column, descending: bool| {
            ids(&listed(&libs, &all, "", Sort { column, descending }))
        };
        assert_eq!(
            sorted(Column::Name, false),
            ["ball6", "flat1", "flat10", "Flat3", "flat6", "v90"]
        );
        assert_eq!(
            sorted(Column::Name, true),
            ["v90", "flat6", "Flat3", "flat10", "flat1", "ball6"]
        );
        assert_eq!(
            sorted(Column::Diameter, false),
            ["flat1", "Flat3", "ball6", "flat6", "flat10", "v90"]
        );
        assert_eq!(
            sorted(Column::Diameter, true),
            ["v90", "flat10", "ball6", "flat6", "Flat3", "flat1"]
        );
        assert_eq!(
            sorted(Column::Kind, false),
            ["ball6", "flat1", "flat10", "Flat3", "flat6", "v90"]
        );
        assert_eq!(
            sorted(Column::Kind, true),
            ["v90", "flat1", "flat10", "Flat3", "flat6", "ball6"]
        );
        // Tools without a T number are last either way.
        assert_eq!(
            sorted(Column::Number, false),
            ["flat6", "flat10", "ball6", "flat1", "Flat3", "v90"]
        );
        assert_eq!(
            sorted(Column::Number, true),
            ["flat1", "ball6", "flat10", "flat6", "Flat3", "v90"]
        );
        assert_eq!(
            sorted(Column::Description, false)
                .first()
                .map(String::as_str),
            Some("flat1")
        );
        // A heading's click sorts by it, a second one reverses, another column starts ascending.
        let s = Sort::default().clicked(Column::Diameter);
        assert_eq!(
            s,
            Sort {
                column: Column::Diameter,
                descending: false
            }
        );
        assert!(s.clicked(Column::Diameter).descending);
        assert_eq!(
            s.clicked(Column::Diameter).clicked(Column::Name),
            Sort::default()
        );
    }

    #[test]
    fn hostile_tools_are_listed_not_fatal() {
        let odd = LibraryView {
            name: "Odd".to_owned(),
            tools: vec![
                json!(null),
                json!({ "id": 7 }),
                json!({ "tool": { "cutter": { "d": "wide" } } }),
                json!([]),
            ],
        };
        assert_eq!(tree(std::slice::from_ref(&odd)).len(), 2);
        for column in Column::ALL {
            for descending in [false, true] {
                assert_eq!(
                    listed(
                        std::slice::from_ref(&odd),
                        &Node::library("Odd"),
                        "",
                        Sort { column, descending }
                    )
                    .len(),
                    4
                );
            }
        }
        assert!(!matches(&json!(null), "x"));
    }

    #[test]
    fn the_kinds_are_the_cutter_tables() {
        let ours: Vec<&str> = KINDS.iter().map(|(k, _)| *k).collect();
        let table: Vec<&str> = labels::CUTTER.rows.iter().map(|(k, _)| *k).collect();
        assert_eq!(ours, table);
    }
}
