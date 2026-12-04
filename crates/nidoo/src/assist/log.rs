//! The turns kept in memory: the last [`KEEP`], newest last.

use std::collections::VecDeque;

use nidoo_assist::view::AssistTurn;

/// How many turns the memory log keeps.
pub const KEEP: usize = 100;

#[derive(Debug, Default)]
pub struct TurnLog {
    turns: VecDeque<AssistTurn>,
}

impl TurnLog {
    pub fn push(&mut self, turn: AssistTurn) {
        if self.turns.len() == KEEP {
            self.turns.pop_front();
        }
        self.turns.push_back(turn);
    }

    /// Up to `limit` turns strictly older than the turn `before` (all of them without it),
    /// newest first, and whether older ones remain. A `before` that is not kept gives an
    /// empty last page.
    pub fn page(&self, limit: usize, before: Option<&str>) -> (Vec<AssistTurn>, bool) {
        let end = match before {
            None => self.turns.len(),
            Some(id) => match self.turns.iter().position(|t| t.id == id) {
                Some(at) => at,
                None => return (Vec::new(), false),
            },
        };
        let start = end.saturating_sub(limit);
        let page = self.turns.range(start..end).rev().cloned().collect();
        (page, start > 0)
    }

    /// Whether the kept turn `id` is flagged as wrongly understood.
    pub fn is_wrong(&self, id: &str) -> bool {
        self.turns.iter().any(|t| t.id == id && t.wrong)
    }

    /// Flags the turn as wrongly understood; false when it is not kept.
    pub fn mark_wrong(&mut self, id: &str) -> bool {
        match self.turns.iter_mut().find(|t| t.id == id) {
            Some(turn) => {
                turn.wrong = true;
                true
            }
            None => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nidoo_assist::view::{OutcomeKind, Trace};

    fn turn(id: &str) -> AssistTurn {
        AssistTurn {
            id: id.into(),
            at: 0,
            client: "page-1".into(),
            text: String::new(),
            simulate: false,
            outcome: OutcomeKind::Failed,
            reply: String::new(),
            question: None,
            trace: Trace::default(),
            wrong: false,
        }
    }

    fn log(ids: &[&str]) -> TurnLog {
        let mut log = TurnLog::default();
        for id in ids {
            log.push(turn(id));
        }
        log
    }

    fn ids(turns: &[AssistTurn]) -> Vec<&str> {
        turns.iter().map(|t| t.id.as_str()).collect()
    }

    #[test]
    fn pages_chain_by_before_without_repeat_or_gap() {
        let log = log(&["a", "b", "c", "d", "e"]);
        let (p1, more1) = log.page(2, None);
        assert_eq!(ids(&p1), ["e", "d"]);
        assert!(more1);
        let (p2, more2) = log.page(2, Some("d"));
        assert_eq!(ids(&p2), ["c", "b"]);
        assert!(more2);
        let (p3, more3) = log.page(2, Some("b"));
        assert_eq!(ids(&p3), ["a"]);
        assert!(!more3);
    }

    #[test]
    fn an_exact_last_page_says_no_more() {
        let (page, more) = log(&["a", "b"]).page(2, None);
        assert_eq!(ids(&page), ["b", "a"]);
        assert!(!more);
    }

    #[test]
    fn an_unknown_before_is_an_empty_last_page() {
        let (page, more) = log(&["a"]).page(10, Some("gone"));
        assert!(page.is_empty());
        assert!(!more);
    }

    #[test]
    fn a_turn_rotated_out_is_an_unknown_before() {
        let mut log = TurnLog::default();
        for i in 0..=KEEP {
            log.push(turn(&i.to_string()));
        }
        let (page, more) = log.page(10, Some("0"));
        assert!(page.is_empty());
        assert!(!more);
    }
}
