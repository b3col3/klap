use std::path::PathBuf;

use klap_domain::Move;

use crate::JournalEvent;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub from: PathBuf,
    pub to: PathBuf,
    pub done: bool,
    pub reverted: bool,
}

/// Lot de renommages reconstruit depuis le journal.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Batch {
    /// Instant de départ, en millisecondes depuis l'époque Unix.
    pub id: u64,
    pub undone: bool,
    /// Annulé, puis refait dans un autre lot.
    pub redone: bool,
    pub steps: Vec<Step>,
    pub created_dirs: Vec<PathBuf>,
}

impl Batch {
    /// Déplacements effectifs, sans les noms temporaires utilisés par les échanges.
    pub fn net_moves(&self) -> Vec<Move> {
        self.combine(|step| step.done && !step.reverted)
    }

    /// Déplacements du lot, même s'il a été annulé depuis.
    pub fn moves(&self) -> Vec<Move> {
        if self.undone {
            self.combine(|step| step.done)
        } else {
            self.net_moves()
        }
    }

    fn combine(&self, keep: impl Fn(&Step) -> bool) -> Vec<Move> {
        let mut moves: Vec<Move> = Vec::new();
        for step in self.steps.iter().filter(|s| keep(s)) {
            match moves.iter_mut().find(|m| m.to == step.from) {
                Some(m) => m.to.clone_from(&step.to),
                None => moves.push(Move {
                    from: step.from.clone(),
                    to: step.to.clone(),
                }),
            }
        }
        moves.retain(|m| m.from != m.to);
        moves
    }

    pub fn can_undo(&self) -> bool {
        !self.undone && self.steps.iter().any(|s| !s.reverted)
    }

    pub fn can_redo(&self) -> bool {
        self.undone && !self.redone && !self.moves().is_empty()
    }
}

/// Regroupe les événements du journal par lot, du plus ancien au plus récent.
pub fn history(events: Vec<JournalEvent>) -> Vec<Batch> {
    let mut batches: Vec<Batch> = Vec::new();
    for event in events {
        let id = match &event {
            JournalEvent::Started { batch }
            | JournalEvent::Planned { batch, .. }
            | JournalEvent::Done { batch, .. }
            | JournalEvent::Reverted { batch, .. }
            | JournalEvent::DirCreated { batch, .. }
            | JournalEvent::Undone { batch }
            | JournalEvent::Redone { batch } => *batch,
        };
        let index = batches.iter().rposition(|b| b.id == id).unwrap_or_else(|| {
            batches.push(Batch {
                id,
                ..Batch::default()
            });
            batches.len() - 1
        });
        let batch = &mut batches[index];
        match event {
            JournalEvent::Started { .. } => {}
            JournalEvent::Planned { from, to, .. } => batch.steps.push(Step {
                from,
                to,
                done: false,
                reverted: false,
            }),
            JournalEvent::Done { step, .. } => {
                if let Some(s) = batch.steps.get_mut(step) {
                    s.done = true;
                }
            }
            JournalEvent::Reverted { step, .. } => {
                if let Some(s) = batch.steps.get_mut(step) {
                    s.reverted = true;
                }
            }
            JournalEvent::DirCreated { path, .. } => batch.created_dirs.push(path),
            JournalEvent::Undone { .. } => batch.undone = true,
            JournalEvent::Redone { .. } => batch.redone = true,
        }
    }
    batches
}
