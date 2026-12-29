// @author kongweiguang

//! Bounded lightweight parser for Mermaid fenced blocks (flowchart, sequence, state, class, ER).

/// Maximum diagram nodes retained so hostile or oversized Mermaid blocks stay responsive.
pub const MAX_MERMAID_NODES: usize = 64;
/// Maximum diagram edges retained per Mermaid card.
pub const MAX_MERMAID_EDGES: usize = 96;

/// Recognized Mermaid diagram family displayed on the preview card badge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MermaidKind {
    /// `flowchart` or `graph` directed node/edge diagram.
    Flowchart,
    /// `sequenceDiagram` participant message timeline.
    Sequence,
    /// `stateDiagram` or `stateDiagram-v2` transition diagram.
    State,
    /// `classDiagram` structural relationship diagram.
    Class,
    /// `erDiagram` entity-relationship diagram.
    Er,
    /// Unrecognized Mermaid syntax rendered cleanly as a labeled source card.
    Other,
}

impl MermaidKind {
    /// Returns a concise human-readable badge label for the preview card header.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Flowchart => "Mermaid Flowchart",
            Self::Sequence => "Mermaid Sequence",
            Self::State => "Mermaid State",
            Self::Class => "Mermaid Class",
            Self::Er => "Mermaid ER",
            Self::Other => "Mermaid Diagram",
        }
    }
}

/// One named node or sequence participant extracted from a Mermaid block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MermaidNode {
    /// Stable node identifier (for example `A` or `Client`).
    pub id: String,
    /// Display label extracted from brackets, quotes, or participant alias.
    pub label: String,
}

/// One directed connection or sequence message extracted from a Mermaid block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MermaidEdge {
    /// Source node or participant identifier.
    pub from: String,
    /// Destination node or participant identifier.
    pub to: String,
    /// Optional edge/message annotation.
    pub label: Option<String>,
}

/// Structured summary of a Mermaid fenced code block for native vector/card rendering.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MermaidDiagram {
    /// Detected diagram family.
    pub kind: MermaidKind,
    /// Optional layout direction (`TD`, `TB`, `LR`, `RL`, `BT`).
    pub direction: Option<String>,
    /// Extracted nodes/participants in declaration order.
    pub nodes: Vec<MermaidNode>,
    /// Extracted edges/messages in source order.
    pub edges: Vec<MermaidEdge>,
}

/// Parses a Mermaid fenced block into a bounded [`MermaidDiagram`] without failing on unknown syntax.
#[must_use]
pub fn parse_mermaid(raw: &str) -> MermaidDiagram {
    let mut kind = MermaidKind::Other;
    let mut direction = None;
    let mut nodes = Vec::new();
    let mut edges = Vec::new();
    let mut header_seen = false;

    for raw_line in raw.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with("%%") {
            continue;
        }
        if !header_seen {
            header_seen = true;
            let mut parts = line.split_ascii_whitespace();
            if let Some(first) = parts.next() {
                kind = classify_header(first);
                if matches!(kind, MermaidKind::Flowchart)
                    && let Some(dir) = parts.next()
                    && matches!(dir, "TD" | "TB" | "LR" | "RL" | "BT")
                {
                    direction = Some(dir.to_owned());
                    continue;
                }
                if kind != MermaidKind::Other {
                    continue;
                }
            }
        }
        if line.starts_with("subgraph ") || line == "end" || line.starts_with("classDef ") {
            continue;
        }
        match kind {
            MermaidKind::Sequence => parse_sequence_line(line, &mut nodes, &mut edges),
            MermaidKind::Flowchart | MermaidKind::State => {
                parse_flow_line(line, &mut nodes, &mut edges);
            }
            _ => {}
        }
    }
    MermaidDiagram {
        kind,
        direction,
        nodes,
        edges,
    }
}

fn classify_header(token: &str) -> MermaidKind {
    let lower = token.to_ascii_lowercase();
    if lower == "flowchart" || lower == "graph" {
        MermaidKind::Flowchart
    } else if lower == "sequencediagram" {
        MermaidKind::Sequence
    } else if lower.starts_with("statediagram") {
        MermaidKind::State
    } else if lower == "classdiagram" {
        MermaidKind::Class
    } else if lower == "erdiagram" {
        MermaidKind::Er
    } else {
        MermaidKind::Other
    }
}

fn parse_sequence_line(line: &str, nodes: &mut Vec<MermaidNode>, edges: &mut Vec<MermaidEdge>) {
    if let Some(rest) = line
        .strip_prefix("participant ")
        .or_else(|| line.strip_prefix("actor "))
    {
        if let Some((id, alias)) = rest.split_once(" as ") {
            upsert_node(nodes, id.trim(), alias.trim().trim_matches('"'));
        } else {
            let id = rest.trim();
            upsert_node(nodes, id, id);
        }
        return;
    }
    for arrow in ["-->>", "->>", "-->", "->"] {
        if let Some((lhs, rhs)) = line.split_once(arrow) {
            let from = lhs.trim();
            let (to_raw, msg) = match rhs.split_once(':') {
                Some((t, m)) => (t.trim(), Some(m.trim().to_owned()).filter(|s| !s.is_empty())),
                None => (rhs.trim(), None),
            };
            let to = to_raw.trim_start_matches(['+', '-']);
            if !from.is_empty() && !to.is_empty() {
                upsert_node(nodes, from, from);
                upsert_node(nodes, to, to);
                push_edge(edges, from, to, msg);
            }
            return;
        }
    }
}

fn parse_flow_line(line: &str, nodes: &mut Vec<MermaidNode>, edges: &mut Vec<MermaidEdge>) {
    for arrow in ["-.->", "==>", "-->", "---", "->"] {
        if let Some((lhs, rhs)) = line.split_once(arrow) {
            let (from_id, from_label) = extract_node_token(lhs.trim());
            let (edge_label, rhs_clean) = extract_edge_label(rhs.trim());
            let (to_id, to_label) = extract_node_token(rhs_clean);
            if !from_id.is_empty() && !to_id.is_empty() {
                upsert_node(nodes, from_id, from_label);
                upsert_node(nodes, to_id, to_label);
                push_edge(edges, from_id, to_id, edge_label);
            }
            return;
        }
    }
    let (id, label) = extract_node_token(line);
    if !id.is_empty() && label != id {
        upsert_node(nodes, id, label);
    }
}

fn extract_edge_label(rhs: &str) -> (Option<String>, &str) {
    if let Some(rest) = rhs.strip_prefix('|')
        && let Some((label, after)) = rest.split_once('|')
    {
        let clean = label.trim();
        let opt = (!clean.is_empty()).then(|| clean.to_owned());
        return (opt, after.trim());
    }
    (None, rhs)
}

fn extract_node_token(raw: &str) -> (&str, &str) {
    let trimmed = raw.trim().trim_end_matches(';');
    for (open, close) in [("((", "))"), ("[\"", "\"]"), ("[", "]"), ("{", "}"), ("(", ")")] {
        if let Some(pos) = trimmed.find(open) {
            let id = trimmed[..pos].trim();
            let tail = &trimmed[pos + open.len()..];
            if let Some(end) = tail.find(close) {
                let label = tail[..end].trim().trim_matches('"');
                if !id.is_empty() {
                    return (id, if label.is_empty() { id } else { label });
                }
            }
        }
    }
    let id = trimmed.split_ascii_whitespace().next().unwrap_or("");
    (id, id)
}

fn upsert_node(nodes: &mut Vec<MermaidNode>, id: &str, label: &str) {
    if id.is_empty() {
        return;
    }
    if let Some(existing) = nodes.iter_mut().find(|n| n.id == id) {
        if existing.label == existing.id && label != id {
            existing.label = label.to_owned();
        }
        return;
    }
    if nodes.len() < MAX_MERMAID_NODES {
        nodes.push(MermaidNode {
            id: id.to_owned(),
            label: if label.is_empty() { id } else { label }.to_owned(),
        });
    }
}

fn push_edge(edges: &mut Vec<MermaidEdge>, from: &str, to: &str, label: Option<String>) {
    if edges.len() < MAX_MERMAID_EDGES {
        edges.push(MermaidEdge {
            from: from.to_owned(),
            to: to.to_owned(),
            label,
        });
    }
}
