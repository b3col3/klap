//! Modèle de vue de la liste des fichiers. Aucun code graphique ici.

use std::{
    cmp::Ordering,
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
};

use klap_application::{
    BuildRenamePlan, EpisodeSource, IdentifyRequest, Outcome, PreviewInput, PreviewIssue,
    ProviderError, ReviewReason, ScannedFile, Settings, TrackJob, VideoContent,
};
use klap_domain::{
    Identification, MediaFile, MediaKind, MediaMatch, Move, ParsedName, PlanItem, PlanStatus,
    ReleaseInfo, RenamePlan, Track, TrackChoice, TrackEdit, TrackKey, TrackKind, TrackRules,
    TrackState, VideoTags, normalize, select_tracks, series_key, split_season_suffix, track_keys,
};

#[derive(Debug, Clone)]
pub enum RowState {
    Waiting,
    Searching,
    Matched(Box<Identification>),
    Review(ReviewReason),
    Failed(ProviderError),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Status {
    Ready,
    Conflict,
    Incomplete,
    Review,
    Failed,
    Searching,
    Waiting,
    Unchanged,
}

pub type Target = Result<PlanItem, PreviewIssue>;

/// Pistes d'une vidéo et ce qu'elles deviendront.
#[derive(Debug, Clone, Default)]
pub struct Tracks {
    pub list: Vec<Track>,
    /// Même ordre que `list`.
    keys: Vec<TrackKey>,
    pub states: Vec<TrackState>,
    pub edit: TrackEdit,
    /// Métadonnées déjà inscrites dans la vidéo.
    written: VideoTags,
    /// Métadonnées à inscrire, s'il en manque.
    pub tags: Option<VideoTags>,
    /// Pistes audio et sous-titres gardés : l'affichage les relit sans cesse.
    kept: [usize; 2],
}

impl Tracks {
    pub fn new(content: VideoContent) -> Self {
        Self {
            keys: track_keys(&content.tracks),
            list: content.tracks,
            written: content.tags,
            ..Self::default()
        }
    }

    pub fn keys(&self) -> &[TrackKey] {
        &self.keys
    }

    /// Choix qui laissent la vidéo telle qu'elle est.
    fn as_chosen(&self) -> TrackChoice {
        let first = |kind| {
            let mut tracks = self.keys.iter().zip(&self.list);
            let found = tracks.find(|(_, t)| t.kind == kind && t.default);
            (kind, found.map(|(k, _)| k.clone()))
        };
        TrackChoice {
            keep: self.keys.iter().map(|k| (k.clone(), true)).collect(),
            launch: TrackKind::ALL.map(first).into(),
        }
    }

    /// Nombre de pistes gardées d'un type.
    pub fn kept(&self, kind: TrackKind) -> usize {
        match kind {
            TrackKind::Audio => self.kept[0],
            TrackKind::Subtitle => self.kept[1],
        }
    }

    fn of(&self, kind: TrackKind) -> impl Iterator<Item = (&TrackKey, &TrackState)> {
        self.keys
            .iter()
            .zip(&self.states)
            .filter(move |(k, _)| k.kind == kind)
    }
}

/// Résultat de la lecture des pistes d'une vidéo.
#[derive(Debug, Clone, Default)]
pub enum TrackInfo {
    #[default]
    Unread,
    /// Le format du fichier n'est pas pris en charge.
    Unsupported,
    Unreadable(String),
    Known(Box<Tracks>),
}

/// Piste affichée dans le détail, pour un fichier ou toute une série.
#[derive(Debug, Clone)]
pub struct TrackLine {
    pub key: TrackKey,
    pub track: Track,
    /// Nombre de fichiers qui contiennent cette piste.
    pub files: usize,
    /// `None` : gardée dans une partie des fichiers seulement.
    pub keep: Option<bool>,
    pub launch: bool,
    /// Une piste seule de son type n'est pas modifiable.
    pub editable: bool,
    /// Dernière piste audio gardée : elle ne peut pas être retirée.
    pub last: bool,
}

#[derive(Debug, Clone)]
pub struct Row {
    pub file: MediaFile,
    pub parsed: ParsedName,
    pub kind_locked: bool,
    /// Source choisie pour ce fichier ; sinon, celle des réglages.
    pub source: Option<EpisodeSource>,
    pub state: RowState,
    pub candidates: Vec<MediaMatch>,
    pub checked: bool,
    pub target: Option<Target>,
    pub tracks: TrackInfo,
    pub choice: TrackChoice,
    /// Les choix faits à la main viennent d'être appliqués au fichier.
    settled: bool,
    /// Série à laquelle le fichier est rattaché dans la liste.
    pub group: Option<usize>,
    /// Dernière identification demandée ; les réponses plus anciennes sont ignorées.
    ticket: u64,
}

/// Épisodes d'une même série, d'après leurs noms de fichiers.
#[derive(Debug, Clone)]
pub struct Group {
    /// Clé de regroupement, stable quand la liste est regroupée à nouveau.
    key: String,
    pub title: String,
    pub members: Vec<usize>,
    pub collapsed: bool,
}

/// Ligne affichée : une série ou un fichier.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Entry {
    Group(usize),
    File(usize),
}

/// Demande d'identification en cours pour une ligne.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ticket {
    pub index: usize,
    number: u64,
}

impl Row {
    fn new(scanned: ScannedFile) -> Self {
        Self {
            file: scanned.file,
            parsed: scanned.parsed,
            kind_locked: false,
            source: None,
            state: RowState::Waiting,
            candidates: vec![],
            checked: false,
            target: None,
            tracks: TrackInfo::Unread,
            choice: TrackChoice::default(),
            settled: false,
            group: None,
            ticket: 0,
        }
    }

    pub fn identification(&self) -> Option<&Identification> {
        match &self.state {
            RowState::Matched(identification) => Some(identification),
            _ => None,
        }
    }

    pub fn kind(&self) -> MediaKind {
        self.identification().map_or(self.parsed.kind, |i| i.kind)
    }

    pub fn status(&self) -> Status {
        match &self.state {
            RowState::Waiting => Status::Waiting,
            RowState::Searching => Status::Searching,
            RowState::Review(_) => Status::Review,
            RowState::Failed(_) => Status::Failed,
            RowState::Matched(_) => match &self.target {
                None => Status::Searching,
                Some(Err(_)) => Status::Incomplete,
                Some(Ok(item)) => match item.status {
                    PlanStatus::Ready => Status::Ready,
                    PlanStatus::Unchanged if self.is_rewritten() => Status::Ready,
                    PlanStatus::Unchanged => Status::Unchanged,
                    PlanStatus::Blocked(_) => Status::Conflict,
                },
            },
        }
    }

    pub fn known_tracks(&self) -> Option<&Tracks> {
        match &self.tracks {
            TrackInfo::Known(tracks) => Some(tracks),
            _ => None,
        }
    }

    /// Changement de pistes à faire, s'il y en a un.
    pub fn edit(&self) -> Option<&TrackEdit> {
        self.known_tracks()
            .map(|t| &t.edit)
            .filter(|e| !e.is_empty())
    }

    /// Métadonnées à inscrire, s'il en manque.
    pub fn new_tags(&self) -> Option<&VideoTags> {
        self.known_tracks()?.tags.as_ref()
    }

    /// Vrai si la vidéo sera recopiée, et pas seulement renommée.
    fn is_rewritten(&self) -> bool {
        self.edit().is_some() || self.new_tags().is_some()
    }

    /// Applique les réglages et les choix au contenu connu de la vidéo.
    fn decide(&mut self, rules: &[(MediaKind, TrackRules)], write_tags: bool) {
        let kind = self.kind();
        let identification = match &self.state {
            RowState::Matched(identification) if write_tags => Some(identification),
            _ => None,
        };
        if let TrackInfo::Known(tracks) = &mut self.tracks {
            let rules = rules.iter().find(|(k, _)| *k == kind);
            let rules = rules.map(|(_, r)| r.clone()).unwrap_or_default();
            tracks.states = select_tracks(&tracks.list, &rules, &self.choice);
            tracks.edit = TrackEdit::new(&tracks.list, &tracks.states);
            tracks.tags = identification.and_then(|i| VideoTags::missing(i, &tracks.written));
            tracks.kept =
                TrackKind::ALL.map(|kind| tracks.of(kind).filter(|(_, s)| s.keep).count());
        }
    }

    pub fn request(&self) -> IdentifyRequest {
        IdentifyRequest {
            parsed: self.parsed.clone(),
            kind_locked: self.kind_locked,
            source: self.source,
            known: self.identification().cloned().map(Box::new),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Filter {
    All,
    Kind(MediaKind),
    Review,
}

impl Filter {
    fn accepts(self, row: &Row) -> bool {
        match self {
            Self::All => true,
            Self::Kind(kind) => row.kind() == kind,
            Self::Review => needs_attention(row.status()),
        }
    }
}

fn needs_attention(status: Status) -> bool {
    matches!(
        status,
        Status::Review | Status::Failed | Status::Conflict | Status::Incomplete
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortKey {
    Current,
    New,
    Status,
}

#[derive(Debug, Default)]
pub struct Library {
    pub root: PathBuf,
    rows: Vec<Row>,
    groups: Vec<Group>,
    /// Fichiers retenus par le filtre et la recherche, même dans une série repliée.
    retained: Vec<usize>,
    visible: Vec<Entry>,
    last_ticket: u64,
    filter: Option<Filter>,
    query: String,
    sort: Option<(SortKey, bool)>,
    rules: Vec<(MediaKind, TrackRules)>,
    /// Les métadonnées sont inscrites dans les vidéos.
    write_tags: bool,
    /// Les sous-dossiers font partie de la liste.
    subfolders: bool,
}

impl Library {
    pub fn load(&mut self, root: PathBuf, files: Vec<ScannedFile>) {
        self.root = root;
        self.rows = files.into_iter().map(Row::new).collect();
        self.groups.clear();
        self.regroup();
        self.refresh();
    }

    /// Les groupes viennent des noms de fichiers et du type : ils ne bougent pas
    /// pendant l'identification, seulement si l'utilisateur change un type. Un
    /// film ou un fichier seul reste une ligne simple.
    pub fn regroup(&mut self) {
        let collapsed: HashSet<String> = self
            .groups
            .drain(..)
            .filter(|g| g.collapsed)
            .map(|g| g.key)
            .collect();
        for row in &mut self.rows {
            row.group = None;
        }
        let mut order: Vec<(String, Vec<usize>)> = Vec::new();
        let mut known: HashMap<String, usize> = HashMap::new();
        for (index, row) in self.rows.iter().enumerate() {
            let Some(key) = series_key(&row.parsed) else {
                continue;
            };
            let position = *known.entry(key.clone()).or_insert_with(|| {
                order.push((key, vec![]));
                order.len() - 1
            });
            order[position].1.push(index);
        }
        for (key, members) in order.into_iter().filter(|(_, m)| m.len() > 1) {
            for &index in &members {
                self.rows[index].group = Some(self.groups.len());
            }
            self.groups.push(Group {
                title: split_season_suffix(&self.rows[members[0]].parsed.title).0,
                members,
                collapsed: collapsed.contains(&key),
                key,
            });
        }
    }

    pub fn group(&self, index: usize) -> Option<&Group> {
        self.groups.get(index)
    }

    pub fn set_collapsed(&mut self, group: usize, collapsed: bool) {
        if let Some(group) = self.groups.get_mut(group) {
            group.collapsed = collapsed;
        }
        self.refresh();
    }

    /// Fichiers d'une série.
    pub fn files(&self, group: usize) -> &[usize] {
        self.groups.get(group).map_or(&[], |g| &g.members)
    }

    fn members(&self, group: usize) -> impl Iterator<Item = &Row> {
        self.files(group).iter().map(|&i| &self.rows[i])
    }

    /// Œuvre commune aux épisodes reconnus ; `None` s'ils divergent.
    pub fn group_media(&self, group: usize) -> Option<&MediaMatch> {
        let mut found = self
            .members(group)
            .filter_map(Row::identification)
            .map(|i| &i.media);
        let first = found.next()?;
        found.all(|m| m.is_same(first)).then_some(first)
    }

    /// Vrai si les épisodes sont rattachés à des œuvres différentes.
    pub fn is_mixed(&self, group: usize) -> bool {
        self.group_media(group).is_none()
            && self.members(group).any(|r| r.identification().is_some())
    }

    /// Propositions de tous les épisodes, sans doublon.
    pub fn group_candidates(&self, group: usize) -> Vec<MediaMatch> {
        let mut found: Vec<MediaMatch> = Vec::new();
        for candidate in self.members(group).flat_map(|r| &r.candidates) {
            if !found.iter().any(|m| m.is_same(candidate)) {
                found.push(candidate.clone());
            }
        }
        found
    }

    /// Statut le plus pressant de la série, et nombre d'épisodes à vérifier.
    pub fn group_status(&self, group: usize) -> (Status, usize) {
        let statuses = || self.members(group).map(Row::status);
        let attention = statuses().filter(|s| needs_attention(*s)).count();
        let worst = statuses().min_by_key(|status| match status {
            Status::Failed => 0,
            Status::Conflict => 1,
            Status::Review => 2,
            Status::Incomplete => 3,
            Status::Searching => 4,
            Status::Waiting => 5,
            Status::Ready => 6,
            Status::Unchanged => 7,
        });
        (worst.unwrap_or(Status::Waiting), attention)
    }

    pub fn has_subfolders(&self) -> bool {
        self.subfolders
    }

    /// Prend en compte les réglages de lecture, de pistes et de métadonnées.
    pub fn set_rules(&mut self, settings: &Settings) {
        self.subfolders = settings.subfolders;
        let rules: Vec<_> = MediaKind::ALL
            .map(|kind| (kind, settings.tracks(kind).clone()))
            .into();
        if rules != self.rules || self.write_tags != settings.write_tags {
            self.rules = rules;
            self.write_tags = settings.write_tags;
            for row in &mut self.rows {
                row.decide(&self.rules, self.write_tags);
            }
        }
    }

    /// Enregistre les pistes lues, si la ligne montre toujours cette vidéo.
    pub fn set_tracks(&mut self, index: usize, video: &Path, tracks: TrackInfo) {
        if let Some(row) = self.rows.get_mut(index)
            && row.file.path == video
        {
            row.tracks = tracks;
            if std::mem::take(&mut row.settled)
                && let TrackInfo::Known(tracks) = &row.tracks
            {
                row.choice = tracks.as_chosen();
            }
            row.decide(&self.rules, self.write_tags);
        }
    }

    /// Vrai si des vidéos pourraient être recopiées : il faut alors connaître le
    /// contenu de toutes avant de renommer.
    pub fn uses_tracks(&self) -> bool {
        self.write_tags
            || self.rules.iter().any(|(_, r)| *r != TrackRules::default())
            || self.rows.iter().any(|r| !r.choice.is_empty())
    }

    /// Modifie les choix de pistes de plusieurs vidéos.
    pub fn choose_tracks(&mut self, files: &[usize], change: impl Fn(&mut TrackChoice, &Tracks)) {
        for &index in files {
            let Some(row) = self.rows.get_mut(index) else {
                continue;
            };
            if let TrackInfo::Known(tracks) = &row.tracks {
                change(&mut row.choice, tracks);
                row.decide(&self.rules, self.write_tags);
            }
        }
    }

    /// Pistes d'un type, réunies par ressemblance d'un fichier à l'autre.
    pub fn track_lines(&self, files: &[usize], kind: TrackKind) -> Vec<TrackLine> {
        let mut lines: Vec<TrackLine> = Vec::new();
        for tracks in files.iter().filter_map(|&i| self.rows[i].known_tracks()) {
            let several = tracks.of(kind).count() > 1;
            let kept = tracks.kept(kind);
            for ((key, state), track) in tracks.keys.iter().zip(&tracks.states).zip(&tracks.list) {
                if key.kind != kind {
                    continue;
                }
                let last = kind == TrackKind::Audio && state.keep && kept == 1;
                if let Some(line) = lines.iter_mut().find(|l| l.key == *key) {
                    line.files += 1;
                    line.keep = line.keep.filter(|k| *k == state.keep);
                    line.launch |= state.keep && state.launch;
                    line.editable |= several;
                    line.last &= last;
                } else {
                    lines.push(TrackLine {
                        key: key.clone(),
                        track: track.clone(),
                        files: 1,
                        keep: Some(state.keep),
                        launch: state.keep && state.launch,
                        editable: several,
                        last,
                    });
                }
            }
        }
        lines
    }

    /// Prépare l'identification d'une ligne et périme les demandes précédentes.
    pub fn begin(&mut self, index: usize) -> Option<(Ticket, IdentifyRequest)> {
        let row = self.rows.get_mut(index)?;
        // Avant de changer d'état : la demande rappelle ce qui était reconnu.
        let request = row.request();
        self.last_ticket += 1;
        row.ticket = self.last_ticket;
        row.state = RowState::Searching;
        let ticket = Ticket {
            index,
            number: row.ticket,
        };
        Some((ticket, request))
    }

    /// Enregistre une réponse, sauf si une demande plus récente l'a remplacée.
    pub fn accept(&mut self, ticket: Ticket, outcome: Outcome) {
        if self
            .rows
            .get(ticket.index)
            .is_some_and(|r| r.ticket == ticket.number)
        {
            self.set_outcome(ticket.index, outcome);
        }
    }

    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    pub fn row(&self, index: usize) -> Option<&Row> {
        self.rows.get(index)
    }

    pub fn row_mut(&mut self, index: usize) -> Option<&mut Row> {
        self.rows.get_mut(index)
    }

    /// Lignes affichées, dans l'ordre d'affichage.
    pub fn visible(&self) -> &[Entry] {
        &self.visible
    }

    pub fn filter(&self) -> Filter {
        self.filter.unwrap_or(Filter::All)
    }

    pub fn set_filter(&mut self, filter: Filter) {
        self.filter = Some(filter);
        self.refresh();
    }

    pub fn set_query(&mut self, query: &str) {
        self.query = normalize(query);
        self.refresh();
    }

    pub fn set_sort(&mut self, sort: Option<(SortKey, bool)>) {
        self.sort = sort;
        self.refresh();
    }

    pub fn count(&self, filter: Filter) -> usize {
        self.rows.iter().filter(|r| filter.accepts(r)).count()
    }

    /// Recalcule les lignes visibles après un changement.
    pub fn refresh(&mut self) {
        let filter = self.filter();
        let mut retained: Vec<usize> = (0..self.rows.len())
            .filter(|&i| {
                let row = &self.rows[i];
                filter.accepts(row) && (self.query.is_empty() || self.matches_query(row))
            })
            .collect();
        if let Some((key, ascending)) = self.sort {
            retained.sort_by(|&a, &b| {
                let order = self.compare(key, a, b);
                if ascending { order } else { order.reverse() }
            });
        }
        // Une série prend la place de son premier épisode retenu.
        let mut shown: HashMap<usize, Vec<usize>> = HashMap::new();
        for &index in &retained {
            if let Some(group) = self.rows[index].group {
                shown.entry(group).or_default().push(index);
            }
        }
        self.visible.clear();
        for &index in &retained {
            let Some(group) = self.rows[index].group else {
                self.visible.push(Entry::File(index));
                continue;
            };
            let Some(members) = shown.remove(&group) else {
                continue;
            };
            self.visible.push(Entry::Group(group));
            if !self.groups[group].collapsed {
                self.visible.extend(members.into_iter().map(Entry::File));
            }
        }
        self.retained = retained;
    }

    fn matches_query(&self, row: &Row) -> bool {
        normalize(&row.file.file_name()).contains(&self.query)
            || self
                .new_name(row)
                .is_some_and(|name| normalize(&name).contains(&self.query))
    }

    fn compare(&self, key: SortKey, a: usize, b: usize) -> Ordering {
        let (a, b) = (&self.rows[a], &self.rows[b]);
        match key {
            SortKey::Current => a.file.file_name().cmp(&b.file.file_name()),
            SortKey::New => self.new_name(a).cmp(&self.new_name(b)),
            SortKey::Status => a.status().cmp(&b.status()),
        }
    }

    /// Nouveau nom à afficher, relatif au dossier analysé quand c'est possible.
    pub fn new_name(&self, row: &Row) -> Option<String> {
        let item = row.target.as_ref()?.as_ref().ok()?;
        let base = if item.destination.parent() == row.file.path.parent() {
            item.destination.parent()?
        } else {
            &self.root
        };
        let shown = item.destination.strip_prefix(base);
        Some(shown.unwrap_or(&item.destination).display().to_string())
    }

    pub fn set_outcome(&mut self, index: usize, outcome: Outcome) {
        let Some(row) = self.rows.get_mut(index) else {
            return;
        };
        row.target = None;
        row.checked = matches!(outcome, Outcome::Matched(_));
        row.state = match outcome {
            Outcome::Matched(identification) => {
                let known = row
                    .candidates
                    .iter()
                    .any(|c| c.is_same(&identification.media));
                if !known {
                    row.candidates = vec![identification.media.clone()];
                }
                RowState::Matched(identification)
            }
            Outcome::Review { reason, candidates } => {
                if !candidates.is_empty() {
                    row.candidates = candidates;
                }
                RowState::Review(reason)
            }
            Outcome::Failed(error) => RowState::Failed(error),
        };
        row.decide(&self.rules, self.write_tags);
    }

    pub fn toggle(&mut self, index: usize, checked: bool) {
        if let Some(row) = self.rows.get_mut(index) {
            row.checked = checked && row.identification().is_some();
        }
    }

    pub fn toggle_visible(&mut self, checked: bool) {
        for index in self.retained.clone() {
            self.toggle(index, checked);
        }
    }

    pub fn toggle_group(&mut self, group: usize, checked: bool) {
        for index in self.files(group).to_vec() {
            self.toggle(index, checked);
        }
    }

    /// Comme [`Self::visible_checked`], pour une série ; le second membre dit
    /// si au moins un épisode peut être coché.
    pub fn group_checked(&self, group: usize) -> (Option<bool>, bool) {
        let files = self.files(group);
        let selectable = files
            .iter()
            .any(|&i| self.rows[i].identification().is_some());
        (self.checked_state(files), selectable)
    }

    /// `Some(true)` si tout est coché, `None` si la sélection est partielle.
    pub fn visible_checked(&self) -> Option<bool> {
        self.checked_state(&self.retained)
    }

    fn checked_state(&self, files: &[usize]) -> Option<bool> {
        let mut selectable = files
            .iter()
            .map(|&i| &self.rows[i])
            .filter(|r| r.identification().is_some())
            .map(|r| r.checked);
        let first = selectable.next().unwrap_or(false);
        selectable.all(|c| c == first).then_some(first)
    }

    /// Lignes cochées et prêtes, telles qu'elles sont affichées.
    pub fn ready_plan(&self) -> RenamePlan {
        RenamePlan {
            items: self
                .rows
                .iter()
                .filter(|r| r.checked && r.status() == Status::Ready)
                .filter_map(|r| r.target.as_ref()?.as_ref().ok().cloned())
                .collect(),
        }
    }

    /// Vidéos cochées et prêtes dont les pistes ou les métadonnées changent.
    pub fn track_jobs(&self) -> Vec<TrackJob> {
        self.rows
            .iter()
            .filter(|r| r.checked && r.status() == Status::Ready && r.is_rewritten())
            .map(|r| TrackJob {
                video: r.file.path.clone(),
                size: r.file.size,
                edit: r.edit().cloned().unwrap_or_default(),
                tags: r.new_tags().cloned(),
            })
            .collect()
    }

    /// Oublie les pistes des vidéos réécrites et retourne leurs lignes. Une
    /// exception faite à la main reste valable : les réglages ne doivent pas
    /// proposer ensuite de retirer ce qui a été gardé exprès.
    pub fn forget_tracks(&mut self, videos: &[PathBuf]) -> Vec<usize> {
        let videos: HashSet<&PathBuf> = videos.iter().collect();
        let mut found = Vec::new();
        for (index, row) in self.rows.iter_mut().enumerate() {
            if videos.contains(&row.file.path) {
                row.tracks = TrackInfo::Unread;
                row.settled = !row.choice.is_empty();
                found.push(index);
            }
        }
        found
    }

    pub fn ready_count(&self) -> usize {
        self.rows
            .iter()
            .filter(|r| r.checked && r.status() == Status::Ready)
            .count()
    }

    /// Lignes traitées et total, tant qu'une identification est en cours.
    pub fn progress(&self) -> Option<(usize, usize)> {
        let pending = self
            .rows
            .iter()
            .filter(|r| matches!(r.state, RowState::Waiting | RowState::Searching))
            .count();
        (pending > 0).then(|| (self.rows.len() - pending, self.rows.len()))
    }

    /// Répercute des déplacements faits sur le disque. Retourne faux si l'un
    /// d'eux concerne un fichier absent de la liste.
    pub fn relocate(&mut self, moves: &[Move]) -> bool {
        let map: HashMap<&Path, &Path> = moves
            .iter()
            .map(|m| (m.from.as_path(), m.to.as_path()))
            .collect();
        let mut found = 0;
        for row in &mut self.rows {
            for path in std::iter::once(&mut row.file.path).chain(&mut row.file.companions) {
                if let Some(to) = map.get(path.as_path()) {
                    *path = to.to_path_buf();
                    found += 1;
                }
            }
        }
        found == map.len()
    }

    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            root: self.root.clone(),
            files: self
                .rows
                .iter()
                .enumerate()
                .filter_map(|(index, row)| {
                    Some(SnapshotFile {
                        index,
                        checked: row.checked,
                        file: row.file.clone(),
                        release: row.parsed.release.clone(),
                        identification: row.identification()?.clone(),
                    })
                })
                .collect(),
        }
    }
}

/// Copie des données nécessaires au calcul des noms, faite hors du fil d'IHM.
pub struct Snapshot {
    root: PathBuf,
    files: Vec<SnapshotFile>,
}

struct SnapshotFile {
    index: usize,
    checked: bool,
    file: MediaFile,
    release: ReleaseInfo,
    identification: Identification,
}

impl Snapshot {
    /// Les fichiers décochés sont calculés à part : ils ne partiront pas, donc
    /// ils ne doivent ni gêner ni libérer un nom pour les autres.
    pub fn preview(&self, builder: &BuildRenamePlan, settings: &Settings) -> Vec<(usize, Target)> {
        let indices: HashMap<&Path, usize> = self
            .files
            .iter()
            .map(|f| (f.file.path.as_path(), f.index))
            .collect();
        let mut targets = Vec::with_capacity(self.files.len());
        for checked in [true, false] {
            let inputs = self
                .files
                .iter()
                .filter(|f| f.checked == checked)
                .map(|f| PreviewInput {
                    file: &f.file,
                    release: &f.release,
                    identification: &f.identification,
                });
            let preview = builder.run(inputs, &self.root, settings);
            for item in preview.plan.items {
                if let Some(index) = indices.get(item.source.as_path()) {
                    targets.push((*index, Ok(item)));
                }
            }
            for (path, issue) in preview.issues {
                if let Some(index) = indices.get(path.as_path()) {
                    targets.push((*index, Err(issue)));
                }
            }
        }
        targets
    }
}

#[cfg(test)]
pub mod tests {
    use std::sync::Arc;

    use klap_application::{FileMover, PortError};
    use klap_domain::{Episode, ProviderId};

    use super::*;

    pub struct NoDisk;

    impl FileMover for NoDisk {
        fn is_occupied(&self, _: &Path, _: &Path) -> bool {
            false
        }
        fn exists(&self, _: &Path) -> bool {
            false
        }
        fn rename(&self, _: &Path, _: &Path) -> Result<(), PortError> {
            Ok(())
        }
        fn create_dirs(&self, _: &Path) -> Result<Vec<PathBuf>, PortError> {
            Ok(vec![])
        }
        fn remove_dir_if_empty(&self, _: &Path) {}
    }

    pub fn scanned(name: &str, kind: MediaKind) -> ScannedFile {
        ScannedFile {
            file: MediaFile {
                path: Path::new("/lib").join(name),
                size: 1,
                companions: vec![],
            },
            parsed: ParsedName {
                kind,
                title: "x".into(),
                year: None,
                season: Some(1),
                episodes: vec![1],
                release: ReleaseInfo::default(),
            },
        }
    }

    pub fn matched(title: &str, kind: MediaKind, number: u32) -> Outcome {
        Outcome::Matched(Box::new(Identification {
            media: MediaMatch {
                provider: ProviderId::Tmdb,
                id: title.into(),
                kind,
                title: title.into(),
                original_title: None,
                aliases: vec![],
                year: Some(2017),
                overview: Some("Résumé.".into()),
                poster_url: None,
                links: klap_domain::Links::default(),
            },
            kind,
            episodes: vec![Episode {
                season: 1,
                number,
                absolute: None,
                title: Some("Secrets".into()),
                id: None,
                aired: None,
            }],
        }))
    }

    fn library() -> Library {
        let mut library = Library::default();
        library.load(
            "/lib".into(),
            vec![
                scanned("b.mkv", MediaKind::Movie),
                scanned("a.mkv", MediaKind::Series),
                scanned("c.mkv", MediaKind::Series),
            ],
        );
        library
    }

    fn preview(library: &mut Library) {
        let builder = BuildRenamePlan::new(Arc::new(NoDisk));
        for (index, target) in library.snapshot().preview(&builder, &Settings::default()) {
            library.row_mut(index).unwrap().target = Some(target);
        }
        library.refresh();
    }

    #[test]
    fn filters_sorts_and_searches() {
        use Entry::{File, Group};
        let mut library = library();
        assert_eq!(library.count(Filter::Kind(MediaKind::Series)), 2);
        library.set_sort(Some((SortKey::Current, true)));
        assert_eq!(library.visible(), [Group(0), File(1), File(2), File(0)]);
        library.set_sort(Some((SortKey::Current, false)));
        assert_eq!(library.visible(), [Group(0), File(2), File(1), File(0)]);
        library.set_filter(Filter::Kind(MediaKind::Series));
        assert_eq!(library.visible(), [Group(0), File(2), File(1)]);
        library.set_query("C.MKV");
        assert_eq!(library.visible(), [Group(0), File(2)]);
        library.set_query("");
        library.set_collapsed(0, true);
        assert_eq!(library.visible(), [Group(0)]);
    }

    #[test]
    fn groups_only_real_series() {
        let mut files = vec![
            scanned("a.mkv", MediaKind::Series),
            scanned("b.mkv", MediaKind::Series),
            scanned("c.mkv", MediaKind::Series),
            scanned("d.mkv", MediaKind::Movie),
            scanned("e.mkv", MediaKind::Movie),
        ];
        files[0].parsed.title = "Hell Mode S2".into();
        files[1].parsed.title = "Seule".into();
        files[2].parsed.title = "hell mode".into();
        let mut library = Library::default();
        library.load("/lib".into(), files);
        let groups: Vec<_> = library.rows().iter().map(|r| r.group).collect();
        assert_eq!(groups, [Some(0), None, Some(0), None, None]);
        assert_eq!(library.group(0).unwrap().title, "Hell Mode");
    }

    #[test]
    fn a_film_leaves_its_series() {
        use Entry::{File, Group};
        let mut library = Library::default();
        let files = vec![scanned("a.mkv", MediaKind::Anime); 3];
        library.load("/lib".into(), files);
        library.set_collapsed(0, true);
        let mut change = |index: usize, kind| {
            library.row_mut(index).unwrap().parsed.kind = kind;
            library.regroup();
            library.refresh();
            library.visible().to_vec()
        };
        assert_eq!(
            change(0, MediaKind::Movie),
            [File(0), Group(0)],
            "the others stay grouped and collapsed"
        );
        assert_eq!(change(1, MediaKind::Movie), [File(0), File(1), File(2)]);
        change(0, MediaKind::Series);
        assert_eq!(
            change(1, MediaKind::Series),
            [Group(0), File(0), File(1), File(2)]
        );
    }

    #[test]
    fn track_choices_follow_the_series() {
        use klap_domain::Language;
        let track = |number, kind, code: &str| Track {
            number,
            kind,
            codec: "AAC".into(),
            language: Language::new(code),
            title: None,
            default: number == 2,
            forced: false,
            hearing_impaired: false,
            visual_impaired: false,
            commentary: false,
            channels: None,
        };
        let known = |tracks: &[Track]| {
            TrackInfo::Known(Box::new(Tracks::new(VideoContent {
                tracks: tracks.to_vec(),
                ..VideoContent::default()
            })))
        };
        let (audio, text) = (TrackKind::Audio, TrackKind::Subtitle);
        let both = [
            track(2, audio, "ja"),
            track(3, audio, "fr"),
            track(4, text, "fr"),
        ];
        let mut library = Library::default();
        library.load(
            "/lib".into(),
            ["a.mkv", "b.mkv"]
                .map(|n| scanned(n, MediaKind::Series))
                .into(),
        );
        library.set_tracks(0, Path::new("/lib/a.mkv"), known(&both));
        library.set_tracks(1, Path::new("/lib/b.mkv"), known(&both[..1]));
        library.set_tracks(1, Path::new("/lib/ancien.mkv"), TrackInfo::Unsupported);
        assert!(!library.uses_tracks());

        let lines = library.track_lines(&[0, 1], audio);
        let shown: Vec<_> = lines
            .iter()
            .map(|l| (l.files, l.editable, l.last))
            .collect();
        assert_eq!(shown, [(2, true, false), (1, true, false)]);
        assert!(!library.track_lines(&[0, 1], text)[0].editable);

        // Une vidéo déjà bien nommée redevient « Prêt » si ses pistes changent.
        library.set_outcome(0, matched("X", MediaKind::Series, 1));
        let unchanged = PlanItem {
            source: "/lib/a.mkv".into(),
            destination: "/lib/a.mkv".into(),
            moves: vec![],
            status: PlanStatus::Unchanged,
        };
        library.row_mut(0).unwrap().target = Some(Ok(unchanged));
        assert_eq!(library.rows()[0].status(), Status::Unchanged);
        library.choose_tracks(&[0, 1], |choice, _| {
            choice.keep.insert(lines[0].key.clone(), false);
        });
        assert_eq!(library.rows()[0].status(), Status::Ready);
        assert_eq!(library.rows()[1].edit(), None, "a single track stays");
        let lines = library.track_lines(&[0], audio);
        assert!(lines[1].last && lines[1].launch);
        assert_eq!(library.track_jobs().len(), 1);
        assert_eq!(library.forget_tracks(&["/lib/a.mkv".into()]), [0]);
        assert!(library.track_jobs().is_empty());
        library.set_tracks(0, Path::new("/lib/a.mkv"), known(&both));
        library.row_mut(0).unwrap().choice = TrackChoice::default();

        // Les réglages dépendent du type.
        let mut settings = Settings::default();
        let french = [Language::new("fr")];
        settings.series_tracks.audio = french.into();
        library.set_rules(&settings);
        assert!(library.uses_tracks());
        assert_eq!(library.rows()[0].known_tracks().unwrap().kept(audio), 1);
        library.set_outcome(0, matched("X", MediaKind::Anime, 1));
        assert_eq!(library.rows()[0].known_tracks().unwrap().kept(audio), 2);
    }

    #[test]
    fn metadata_is_written_once() {
        let mut library = library();
        let path = Path::new("/lib/a.mkv");
        let known = |tags| {
            TrackInfo::Known(Box::new(Tracks::new(VideoContent {
                tags,
                ..VideoContent::default()
            })))
        };
        library.set_rules(&Settings::default());
        library.set_tracks(1, path, known(VideoTags::default()));
        assert!(library.track_jobs().is_empty(), "nothing is known yet");
        library.set_outcome(1, matched("Dark", MediaKind::Series, 1));
        preview(&mut library);
        let job = library.track_jobs().remove(0);
        assert!(job.edit.is_empty());
        let tags = job.tags.unwrap();
        assert_eq!(tags.title.as_deref(), Some("Secrets"));

        library.set_tracks(1, path, known(tags));
        assert!(library.track_jobs().is_empty());
        library.set_tracks(1, path, known(VideoTags::default()));
        library.set_rules(&Settings {
            write_tags: false,
            ..Settings::default()
        });
        assert!(library.track_jobs().is_empty());
    }

    #[test]
    fn a_series_sums_up_its_episodes() {
        let mut library = library();
        assert_eq!(library.group_checked(0), (Some(false), false));
        assert!(!library.is_mixed(0));
        library.set_outcome(1, matched("Dark", MediaKind::Series, 1));
        library.set_outcome(
            2,
            Outcome::Review {
                reason: ReviewReason::Uncertain,
                candidates: vec![],
            },
        );
        preview(&mut library);
        assert_eq!(library.group_status(0), (Status::Review, 1));
        assert_eq!(library.group_media(0).unwrap().title, "Dark");

        library.set_outcome(2, matched("Autre", MediaKind::Series, 2));
        preview(&mut library);
        assert_eq!(library.group_status(0), (Status::Ready, 0));
        assert!(library.is_mixed(0), "the episodes disagree");
        assert_eq!(library.group_candidates(0).len(), 2);

        assert_eq!(library.group_checked(0), (Some(true), true));
        library.toggle(1, false);
        assert_eq!(library.group_checked(0), (None, true));
        // Une série repliée reste concernée par « tout cocher ».
        library.set_collapsed(0, true);
        library.toggle_visible(true);
        assert_eq!(library.group_checked(0), (Some(true), true));
        library.toggle_group(0, false);
        assert_eq!(library.group_checked(0), (Some(false), true));
    }

    #[test]
    fn late_answers_do_not_replace_a_choice() {
        let mut library = library();
        let (old, _) = library.begin(1).unwrap();
        let (new, _) = library.begin(1).unwrap();
        library.accept(new, matched("Choisie", MediaKind::Series, 1));
        library.accept(old, matched("Tardive", MediaKind::Series, 1));
        let title = |l: &Library| {
            let row = &l.rows()[1];
            row.identification().map(|i| i.media.title.clone())
        };
        assert_eq!(title(&library).as_deref(), Some("Choisie"));
        library.load("/lib".into(), vec![scanned("a.mkv", MediaKind::Series); 2]);
        library.accept(new, matched("Tardive", MediaKind::Series, 1));
        assert_eq!(title(&library), None);
    }

    #[test]
    fn plans_only_checked_and_ready_rows() {
        let mut library = library();
        assert_eq!(library.progress(), Some((0, 3)));
        library.set_outcome(0, matched("Dune", MediaKind::Movie, 1));
        library.set_outcome(1, matched("Dark", MediaKind::Series, 1));
        library.set_outcome(
            2,
            Outcome::Review {
                reason: ReviewReason::Uncertain,
                candidates: vec![],
            },
        );
        preview(&mut library);
        assert_eq!(library.progress(), None);
        assert_eq!(library.ready_count(), 2);
        assert_eq!(library.count(Filter::Review), 1);
        assert_eq!(
            library.new_name(&library.rows()[1]).unwrap(),
            "Séries/Dark/Saison 01/Dark - S01-E01 - Secrets.mkv"
        );

        library.toggle(0, false);
        library.toggle(2, true);
        assert_eq!(library.visible_checked(), None);
        assert_eq!(library.ready_plan().items.len(), 1);
        library.toggle_visible(true);
        assert_eq!(library.visible_checked(), Some(true));
        assert!(
            !library.rows()[2].checked,
            "an unidentified file cannot be selected"
        );
    }

    #[test]
    fn unchecking_a_duplicate_frees_the_other() {
        let mut library = library();
        library.set_outcome(1, matched("Dark", MediaKind::Series, 1));
        library.set_outcome(2, matched("Dark", MediaKind::Series, 1));
        preview(&mut library);
        assert_eq!(library.rows()[1].status(), Status::Conflict);
        library.toggle(2, false);
        preview(&mut library);
        assert_eq!(library.rows()[1].status(), Status::Ready);
    }

    #[test]
    fn follows_files_moved_on_disk() {
        let mut library = library();
        let step = |from: &str, to: &str| Move {
            from: from.into(),
            to: to.into(),
        };
        // Échange : chaque chemin n'est remplacé qu'une fois.
        assert!(library.relocate(&[
            step("/lib/a.mkv", "/lib/b.mkv"),
            step("/lib/b.mkv", "/lib/a.mkv")
        ]));
        assert_eq!(library.rows()[0].file.path, Path::new("/lib/a.mkv"));
        assert_eq!(library.rows()[1].file.path, Path::new("/lib/b.mkv"));
        assert!(!library.relocate(&[step("/ailleurs", "/x")]));
    }
}
