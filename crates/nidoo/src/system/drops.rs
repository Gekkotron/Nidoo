//! Groups history drops into episodes: a stretch of ticks with drops, closed by the first
//! tick without any.

use crate::history::DropBatch;

#[derive(Debug, Default)]
pub struct DropWatch {
    open: Option<DropBatch>,
}

impl DropWatch {
    /// Feeds one tick's drops. Returns the whole episode on the first quiet tick.
    pub fn tick(&mut self, batch: Option<DropBatch>) -> Option<DropBatch> {
        match batch {
            Some(b) => {
                self.open = Some(match self.open {
                    Some(o) => DropBatch {
                        count: o.count + b.count,
                        first_at: o.first_at.min(b.first_at),
                        last_at: o.last_at.max(b.last_at),
                    },
                    None => b,
                });
                None
            }
            None => self.open.take(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_episode_closes_on_the_first_quiet_tick() {
        let mut w = DropWatch::default();
        assert_eq!(
            w.tick(Some(DropBatch {
                count: 3,
                first_at: 100,
                last_at: 110
            })),
            None
        );
        assert_eq!(
            w.tick(Some(DropBatch {
                count: 2,
                first_at: 150,
                last_at: 170
            })),
            None
        );
        assert_eq!(
            w.tick(None),
            Some(DropBatch {
                count: 5,
                first_at: 100,
                last_at: 170
            })
        );
        assert_eq!(w.tick(None), None);
    }
}
