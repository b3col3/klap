use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

use klap_domain::{Move, PlanItem, PlanStatus, RenamePlan};

use crate::{FileMover, JournalEvent, PortError, RenameJournal, history};

#[derive(Debug, Clone, Default)]
pub struct ApplyReport {
    pub batch: u64,
    /// Vidéos renommées : ancien chemin, nouveau chemin.
    pub renamed: Vec<Move>,
    /// Tous les fichiers déplacés, sous-titres compris.
    pub moves: Vec<Move>,
    pub failures: Vec<(PathBuf, PortError)>,
}

#[derive(Debug, Clone, Default)]
pub struct UndoReport {
    pub restored: usize,
    /// Déplacements effectués pour revenir en arrière ; vide en cas d'échec partiel.
    pub moves: Vec<Move>,
    pub failures: Vec<(PathBuf, PortError)>,
}

/// Exécute un plan validé par l'utilisateur.
#[derive(Clone)]
pub struct ApplyRenamePlan {
    mover: Arc<dyn FileMover>,
    journal: Arc<dyn RenameJournal>,
}

impl ApplyRenamePlan {
    pub fn new(mover: Arc<dyn FileMover>, journal: Arc<dyn RenameJournal>) -> Self {
        Self { mover, journal }
    }

    pub fn run(&self, plan: &RenamePlan) -> Result<ApplyReport, PortError> {
        let mut run = Run {
            mover: self.mover.as_ref(),
            journal: self.journal.as_ref(),
            batch: self.next_batch()?,
            step: 0,
        };
        run.journal
            .append(&JournalEvent::Started { batch: run.batch })?;
        let mut report = ApplyReport {
            batch: run.batch,
            ..ApplyReport::default()
        };

        // Un nom à la fois quitté et convoité (échange, changement de casse)
        // passe par un nom temporaire.
        let key = |p: &Path| p.to_string_lossy().to_lowercase();
        let wanted: HashSet<String> = plan
            .ready()
            .flat_map(|i| i.moves.iter().map(|m| key(&m.to)))
            .collect();

        let mut items: Vec<Tracked> = plan.ready().map(Tracked::new).collect();
        for index in 0..items.len() {
            for m in 0..items[index].moves.len() {
                let from = items[index].moves[m].0.from.clone();
                if !wanted.contains(&key(&from)) {
                    continue;
                }
                let temporary =
                    from.with_file_name(format!(".klap-{}-{}.tmp", run.batch, run.step));
                if let Err(error) = run.advance(&mut items[index].moves[m].1, &temporary) {
                    items[index].error = Some(error);
                    run.unwind(&mut items, index);
                    break;
                }
            }
        }

        for index in 0..items.len() {
            for m in 0..items[index].moves.len() {
                if items[index].error.is_some() {
                    break;
                }
                let to = items[index].moves[m].0.to.clone();
                if let Err(error) = run.finish(&mut items[index].moves[m].1, &to) {
                    // Une vidéo et ses sous-titres bougent ensemble ou pas du tout.
                    items[index].error = Some(error);
                    run.unwind(&mut items, index);
                }
            }
        }

        for item in items {
            match item.error {
                Some(error) => report.failures.push((item.source, error)),
                None => {
                    report.moves.extend(item.moves.into_iter().map(|(m, _)| m));
                    report.renamed.push(Move {
                        from: item.source,
                        to: item.destination,
                    });
                }
            }
        }
        Ok(report)
    }

    fn next_batch(&self) -> Result<u64, PortError> {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX));
        let last = history(self.journal.read()?).last().map_or(0, |b| b.id);
        Ok(now.max(last + 1))
    }
}

struct Run<'a> {
    mover: &'a dyn FileMover,
    journal: &'a dyn RenameJournal,
    batch: u64,
    step: usize,
}

impl Run<'_> {
    fn rename(&mut self, from: &Path, to: &Path) -> Result<(), PortError> {
        let (batch, step) = (self.batch, self.step);
        self.journal.append(&JournalEvent::Planned {
            batch,
            step,
            from: from.to_path_buf(),
            to: to.to_path_buf(),
        })?;
        self.step += 1;
        let result = self.mover.rename(from, to);
        // Si cette écriture échoue, l'annulation vérifie l'état réel du disque.
        let event = match result {
            Ok(()) => JournalEvent::Done { batch, step },
            Err(_) => JournalEvent::Reverted { batch, step },
        };
        if let Err(error) = self.journal.append(&event) {
            tracing::error!(%error, "journal write failed");
        }
        result
    }

    /// Déplace un fichier et retient son nouvel emplacement.
    fn advance(&mut self, current: &mut PathBuf, to: &Path) -> Result<(), PortError> {
        self.rename(current, to)?;
        *current = to.to_path_buf();
        Ok(())
    }

    fn finish(&mut self, current: &mut PathBuf, to: &Path) -> Result<(), PortError> {
        if let Some(parent) = to.parent() {
            for path in self.mover.create_dirs(parent)? {
                self.journal.append(&JournalEvent::DirCreated {
                    batch: self.batch,
                    path,
                })?;
            }
        }
        self.advance(current, to)
    }

    /// Remet un élément en échec à sa place. Si un autre élément a pris cette
    /// place entre-temps, il est défait d'abord.
    fn unwind(&mut self, items: &mut [Tracked], index: usize) {
        for m in 0..items[index].moves.len() {
            let (planned, current) = &items[index].moves[m];
            let (origin, current) = (planned.from.clone(), current.clone());
            if current == origin {
                continue;
            }
            let squatter = items.iter().position(|item| {
                item.error.is_none() && item.moves.iter().any(|(_, now)| *now == origin)
            });
            if let Some(squatter) = squatter {
                items[squatter].error = Some(PortError::new(format!(
                    "cancelled because {} could not be renamed",
                    origin.display()
                )));
                self.unwind(items, squatter);
            }
            if let Err(error) = self.advance(&mut items[index].moves[m].1, &origin) {
                tracing::error!(%error, file = %current.display(), "file could not be put back");
                items[index].error = Some(PortError::new(format!(
                    "{error} (file is now at {})",
                    current.display()
                )));
            }
        }
    }
}

/// Élément en cours d'exécution, avec l'emplacement actuel de chaque fichier.
struct Tracked {
    source: PathBuf,
    destination: PathBuf,
    moves: Vec<(Move, PathBuf)>,
    error: Option<PortError>,
}

impl Tracked {
    fn new(item: &PlanItem) -> Self {
        Self {
            source: item.source.clone(),
            destination: item.destination.clone(),
            moves: item
                .moves
                .iter()
                .map(|m| (m.clone(), m.from.clone()))
                .collect(),
            error: None,
        }
    }
}

/// Annule le dernier lot encore annulable.
#[derive(Clone)]
pub struct UndoRename {
    mover: Arc<dyn FileMover>,
    journal: Arc<dyn RenameJournal>,
}

impl UndoRename {
    pub fn new(mover: Arc<dyn FileMover>, journal: Arc<dyn RenameJournal>) -> Self {
        Self { mover, journal }
    }

    /// Retourne `None` s'il n'y a rien à annuler.
    pub fn run(&self) -> Result<Option<UndoReport>, PortError> {
        let batches = history(self.journal.read()?);
        let Some(batch) = batches.into_iter().rfind(crate::Batch::can_undo) else {
            return Ok(None);
        };

        let mut report = UndoReport::default();
        for (index, step) in batch.steps.iter().enumerate().rev() {
            if step.reverted {
                continue;
            }
            // Interruption entre l'annonce et le déplacement : rien à défaire.
            let never_happened = !step.done && self.mover.exists(&step.from);
            if !never_happened {
                if let Err(error) = self.mover.rename(&step.to, &step.from) {
                    report.failures.push((step.to.clone(), error));
                    continue;
                }
                report.restored += 1;
            }
            self.journal.append(&JournalEvent::Reverted {
                batch: batch.id,
                step: index,
            })?;
        }
        for dir in batch.created_dirs.iter().rev() {
            self.mover.remove_dir_if_empty(dir);
        }
        if report.failures.is_empty() {
            let undone = batch.net_moves().into_iter();
            report.moves = undone
                .map(|m| Move {
                    from: m.to,
                    to: m.from,
                })
                .collect();
            self.journal
                .append(&JournalEvent::Undone { batch: batch.id })?;
        }
        Ok(Some(report))
    }
}

/// Refait un lot annulé, dans un nouveau lot lui-même annulable.
#[derive(Clone)]
pub struct RedoRename {
    mover: Arc<dyn FileMover>,
    journal: Arc<dyn RenameJournal>,
}

impl RedoRename {
    pub fn new(mover: Arc<dyn FileMover>, journal: Arc<dyn RenameJournal>) -> Self {
        Self { mover, journal }
    }

    /// Retourne `None` si ce lot ne peut pas être refait.
    pub fn run(&self, batch: u64) -> Result<Option<ApplyReport>, PortError> {
        let batches = history(self.journal.read()?);
        let wanted = |b: &crate::Batch| b.id == batch && b.can_redo();
        let Some(undone) = batches.into_iter().find(wanted) else {
            return Ok(None);
        };
        // Un premier essai a pu en refaire une partie.
        let mut moves = undone.moves();
        moves.retain(|m| self.mover.exists(&m.from) || !self.mover.exists(&m.to));

        let plan = RenamePlan::from_moves(&moves, |to, from| self.mover.is_occupied(to, from));
        let mut report = ApplyReport::default();
        if plan.ready().next().is_some() {
            let apply = ApplyRenamePlan::new(self.mover.clone(), self.journal.clone());
            report = apply.run(&plan)?;
        }
        for item in plan.items {
            if let PlanStatus::Blocked(blocker) = item.status {
                report.failures.push((item.source, PortError::new(blocker)));
            }
        }
        if report.failures.is_empty() {
            self.journal.append(&JournalEvent::Redone { batch })?;
        }
        Ok(Some(report))
    }
}
