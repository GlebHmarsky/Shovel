//! The stable History graph, one row at a time. Stashes annotate their actual
//! base without taking ownership of an ordinary branch lane. Lanes name commits
//! by their whole hash; a comparison looks at the first eight bytes first.
use serde::{Deserialize, Serialize};

pub const MAX_LANES: usize = 64;
pub const MAX_DISPLAY_LANES: usize = MAX_LANES + 1;
/// The open lanes before a row; enough to draw every following row.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Lanes {
    lanes: Vec<Lane>,
    next_color: usize,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
struct Lane {
    /// The commit this lane waits for; `None` is a free lane.
    key: Option<Hash>,
    color: usize,
}
/// A whole commit hash (SHA-1 or SHA-256), zero-padded. Equality compares the
/// first eight bytes before the rest.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct Hash {
    prefix: u64,
    rest: [u8; 24],
}
impl Hash {
    pub(crate) fn new(hash: &[u8]) -> Self {
        let mut bytes = [0; 32];
        let n = hash.len().min(32);
        bytes[..n].copy_from_slice(&hash[..n]);
        let mut rest = [0; 24];
        rest.copy_from_slice(&bytes[8..]);
        Self { prefix: key(hash), rest }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Line {
    pub from: usize,
    pub from_y: f32,
    pub to: usize,
    pub to_y: f32,
    pub color: usize,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Row {
    /// Display lane of the commit or stash marker.
    pub node: usize,
    pub color: usize,
    pub width: usize,
    pub is_merge: bool,
    pub stash_link: Option<StashLink>,
    pub lines: Vec<Line>,
}
impl Row {
    pub fn is_stash(&self) -> bool {
        matches!(self.stash_link, Some(StashLink::Leaf { .. }))
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub enum StashLink {
    Leaf { first: bool, shared: bool },
    Base { lane: usize, shared: bool },
}

#[derive(Clone, Copy)]
pub(crate) enum Placement {
    Commit {
        stashes: usize,
        vertical_stash: bool,
    },
    Stash {
        first: bool,
        shared: bool,
        vertical: bool,
    },
}
#[derive(Debug, thiserror::Error)]
pub enum GraphError {
    #[error("history exceeds the supported graph width")]
    TooWide,
    #[error("history is not a valid topological sequence")]
    InvalidTopology,
}
impl Lanes {
    pub fn is_empty(&self) -> bool {
        self.lanes.is_empty()
    }
    /// Lanes and colors are bounded; a stored checkpoint outside them is refused.
    pub(crate) fn valid(&self) -> bool {
        self.lanes.len() <= MAX_LANES && self.lanes.iter().all(|lane| lane.color < usize::MAX / 2)
    }
    pub(crate) fn bytes(&self) -> usize {
        std::mem::size_of::<Self>() + self.lanes.capacity() * std::mem::size_of::<Lane>()
    }

    fn allocate(&mut self, key: Hash) -> Result<usize, GraphError> {
        let lane = Lane { key: Some(key), color: self.next_color };
        self.next_color += 1;
        if let Some(index) = self.lanes.iter().position(|l| l.key.is_none()) {
            self.lanes[index] = lane;
            return Ok(index);
        }
        if self.lanes.len() >= MAX_LANES {
            return Err(GraphError::TooWide);
        }
        self.lanes.push(lane);
        Ok(self.lanes.len() - 1)
    }

    fn passing(lanes: &[Lane]) -> impl Iterator<Item = (usize, &Lane)> {
        lanes.iter().enumerate().filter(|(_, l)| l.key.is_some())
    }

    /// Place one row and advance the lanes past it. Without `lines` the row
    /// keeps only its node, color and width (enough to index a stream).
    pub(crate) fn step(
        &mut self,
        hash: &[u8],
        parents: &[&[u8]],
        placement: Placement,
        lines: bool,
    ) -> Result<Row, GraphError> {
        let key = Hash::new(hash);
        if parents.len() > MAX_LANES || self.lanes.len() > MAX_LANES {
            return Err(GraphError::TooWide);
        }
        if let Placement::Stash { first, shared, vertical } = placement {
            let [base] = parents else {
                return Err(GraphError::InvalidTopology);
            };
            let base = Hash::new(base);
            let row_lines = if lines {
                Self::passing(&self.lanes)
                    .map(|(i, l)| Line { from: i, from_y: 0., to: i, to_y: 1., color: l.color })
                    .collect()
            } else {
                Vec::new()
            };
            // Predict the base's lane without reserving it or advancing branch colors.
            let base_lane = self
                .lanes
                .iter()
                .position(|lane| lane.key == Some(base))
                .or_else(|| self.lanes.iter().position(|lane| lane.key.is_none()))
                .unwrap_or(self.lanes.len());
            if base_lane >= MAX_LANES {
                return Err(GraphError::TooWide);
            }
            let node = if vertical { base_lane } else { self.lanes.len().max(base_lane + 1) };
            return Ok(Row {
                node,
                color: 0,
                width: self.lanes.len().max(node + 1),
                is_merge: false,
                stash_link: Some(StashLink::Leaf { first, shared }),
                lines: row_lines,
            });
        }
        let existing = self.lanes.iter().position(|l| l.key == Some(key));
        let node = match existing {
            Some(i) => i,
            None => self.allocate(key)?,
        };
        let before = if lines { self.lanes.clone() } else { Vec::new() };
        let before_len = self.lanes.len();
        let stash_link = match placement {
            Placement::Commit { stashes, vertical_stash } if stashes > 0 => Some(StashLink::Base {
                lane: if vertical_stash { node } else { before_len },
                shared: stashes > 1,
            }),
            _ => None,
        };
        let color = self.lanes[node].color;
        for lane in &mut self.lanes {
            if lane.key == Some(key) {
                lane.key = None;
            }
        }
        let mut unique: Vec<Hash> = Vec::with_capacity(parents.len());
        for parent in parents.iter().map(|parent| Hash::new(parent)) {
            if !unique.contains(&parent) {
                unique.push(parent);
            }
        }
        let mut outgoing = Vec::with_capacity(unique.len());
        for (p, parent) in unique.iter().enumerate() {
            if p == 0 {
                self.lanes[node] = Lane { key: Some(*parent), color };
                outgoing.push(node);
            } else {
                let target = match self.lanes.iter().position(|l| l.key == Some(*parent)) {
                    Some(i) => i,
                    None => self.allocate(*parent)?,
                };
                outgoing.push(target);
            }
        }
        let stash_width = match stash_link {
            Some(StashLink::Base { lane, .. }) => lane + 1,
            _ => 0,
        };
        let width = before_len.max(self.lanes.len()).max(stash_width);
        let mut row_lines = Vec::new();
        if lines {
            for (i, lane) in Self::passing(&before) {
                if lane.key == Some(key) {
                    if existing.is_some() || i != node {
                        row_lines.push(Line { from: i, from_y: 0., to: node, to_y: 0.5, color: lane.color });
                    }
                } else {
                    row_lines.push(Line { from: i, from_y: 0., to: i, to_y: 1., color: lane.color });
                }
            }
            for lane in outgoing {
                row_lines.push(Line {
                    from: node,
                    from_y: 0.5,
                    to: lane,
                    to_y: 1.,
                    color: self.lanes[lane].color,
                });
            }
        }
        while self.lanes.last().is_some_and(|l| l.key.is_none()) {
            self.lanes.pop();
        }
        Ok(Row {
            node,
            color,
            width,
            is_merge: unique.len() > 1,
            stash_link,
            lines: row_lines,
        })
    }
}

/// The lane key of a hash: its first eight bytes.
pub(crate) fn key(hash: &[u8]) -> u64 {
    let mut bytes = [0; 8];
    let n = hash.len().min(8);
    bytes[..n].copy_from_slice(&hash[..n]);
    u64::from_le_bytes(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::hash::{Hash, Hasher};

    /// A 20-byte hash for a commit name.
    fn name(text: &str) -> Vec<u8> {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        text.hash(&mut hasher);
        let word = hasher.finish().to_le_bytes();
        word.iter().chain(&word).chain(&word[..4]).copied().collect()
    }
    /// Rows for named commits, as a stream would place them.
    fn build<'a>(
        commits: impl IntoIterator<Item = (&'a str, &'a [String], Placement)>,
        cursor: &Lanes,
    ) -> Result<(Vec<Row>, Lanes), GraphError> {
        let mut lanes = cursor.clone();
        let rows = commits
            .into_iter()
            .map(|(hash, parents, placement)| {
                let parents = parents.iter().map(|p| name(p)).collect::<Vec<_>>();
                let parents = parents.iter().map(Vec::as_slice).collect::<Vec<_>>();
                lanes.step(&name(hash), &parents, placement, true)
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok((rows, lanes))
    }
    const COMMIT: Placement = Placement::Commit {
        stashes: 0,
        vertical_stash: false,
    };

    #[test]
    fn page_boundaries_preserve_graph_exactly() {
        let commits = [
            ("merge", vec!["left".into(), "right".into()]),
            ("left", vec!["base".into()]),
            ("right", vec!["base".into()]),
            ("base", vec![]),
        ];
        fn project(commits: &[(&str, Vec<String>)], cursor: &Lanes) -> (Vec<Row>, Lanes) {
            build(
                commits.iter().map(|(h, p)| (*h, p.as_slice(), COMMIT)),
                cursor,
            )
            .unwrap()
        }
        let (all, end) = project(&commits, &Lanes::default());
        let (mut first, cursor) = project(&commits[..2], &Lanes::default());
        let (last, split_end) = project(&commits[2..], &cursor);
        first.extend(last);
        assert_eq!(all, first);
        assert_eq!(end, split_end);
        assert!(end.lanes.is_empty());
    }
    #[test]
    fn many_stashes_share_a_rail_without_reserving_commit_lanes() {
        let parents = vec!["base".into()];
        let hashes = (0..256).map(|i| format!("stash{i}")).collect::<Vec<_>>();
        let (rows, cursor) = build(
            hashes.iter().enumerate().map(|(index, h)| {
                (
                    h.as_str(),
                    parents.as_slice(),
                    Placement::Stash {
                        first: index == 0,
                        shared: true,
                        vertical: false,
                    },
                )
            }),
            &Lanes::default(),
        )
        .unwrap();
        for (index, row) in rows.iter().enumerate() {
            assert_eq!(
                row.stash_link,
                Some(StashLink::Leaf {
                    first: index == 0,
                    shared: true
                })
            );
            assert_eq!((row.node, row.width), (1, 2));
            assert!(row.lines.is_empty());
        }
        assert_eq!(cursor, Lanes::default());
        let (base, end) = build(
            [(
                "base",
                &[][..],
                Placement::Commit {
                    stashes: hashes.len(),
                    vertical_stash: false,
                },
            )],
            &cursor,
        )
        .unwrap();
        assert_eq!(base[0].node, 0);
        assert_eq!(
            base[0].stash_link,
            Some(StashLink::Base {
                lane: 1,
                shared: true
            })
        );
        assert_eq!(end.next_color, 1);
        assert!(end.lanes.is_empty());
    }

    #[test]
    fn stash_leaves_keep_commit_edges_intact_when_two_tips_share_a_parent() {
        let parents = ["common".to_owned()];
        let ordinary = [
            ("current", &parents[..], COMMIT),
            ("previous", &parents[..], COMMIT),
            ("common", &[][..], COMMIT),
        ];
        let stash_parents = ["previous".to_owned()];
        let with_stash = [
            ordinary[0],
            (
                "stash",
                &stash_parents[..],
                Placement::Stash {
                    first: true,
                    shared: false,
                    vertical: false,
                },
            ),
            (
                "previous",
                &parents[..],
                Placement::Commit {
                    stashes: 1,
                    vertical_stash: false,
                },
            ),
            ordinary[2],
        ];
        let (expected, expected_cursor) = build(ordinary, &Lanes::default()).unwrap();
        let (mut rows, cursor) = build(with_stash, &Lanes::default()).unwrap();
        let stash = rows.remove(1);
        assert_eq!(stash.node, rows[1].node + 1);
        assert_eq!(
            stash.lines,
            vec![Line {
                from: 0,
                from_y: 0.,
                to: 0,
                to_y: 1.,
                color: 0
            }]
        );
        assert_eq!(
            rows[1].stash_link.take(),
            Some(StashLink::Base {
                lane: stash.node,
                shared: false
            })
        );
        rows[1].width -= 1;
        assert_eq!(rows, expected);
        assert_eq!(cursor, expected_cursor);
    }

    #[test]
    fn stash_lane_stays_outside_live_branches_at_the_width_limit() {
        let cursor = Lanes {
            lanes: (0..MAX_LANES)
                .map(|color| Lane {
                    key: Some(super::Hash::new(&name(&format!("parent{color}")))),
                    color,
                })
                .collect(),
            next_color: MAX_LANES,
        };
        let parents = ["parent0".to_owned()];
        let (stash, continuation) = build(
            [(
                "stash",
                &parents[..],
                Placement::Stash {
                    first: true,
                    shared: false,
                    vertical: false,
                },
            )],
            &cursor,
        )
        .unwrap();
        let (base, _) = build(
            [(
                "parent0",
                &[][..],
                Placement::Commit {
                    stashes: 1,
                    vertical_stash: false,
                },
            )],
            &continuation,
        )
        .unwrap();
        assert_eq!(continuation, cursor);
        assert_eq!(stash[0].node, MAX_LANES);
        assert_eq!(stash[0].width, MAX_DISPLAY_LANES);
        assert_eq!(stash[0].lines.len(), MAX_LANES);
        assert_eq!(base[0].node, 0);
        assert_eq!(
            base[0].stash_link,
            Some(StashLink::Base {
                lane: stash[0].node,
                shared: false
            })
        );
        assert_eq!(base[0].width, MAX_DISPLAY_LANES);
    }
}
