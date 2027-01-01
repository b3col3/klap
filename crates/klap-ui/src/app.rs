use std::{
    collections::HashSet,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use fluent_bundle::FluentValue;
use futures::StreamExt as _;
use gpui_kit::{
    Anchor, AnyElement, App, AppContext as _, Context, Div, Entity, ExternalPaths, FocusHandle,
    Focusable as _, Image, InteractiveElement as _, IntoElement, KeyBinding, ParentElement as _,
    PathPromptOptions, Render, SharedString, Styled as _, Subscription, Task, Window, actions,
    component::{
        ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _, StyledExt as _, Theme,
        ThemeMode, TitleBar, WindowExt as _,
        alert::Alert,
        button::{Button, ButtonVariants as _},
        checkbox::Checkbox,
        empty::{Empty, EmptyContent, EmptyDescription, EmptyHeader, EmptyMedia, EmptyTitle},
        h_flex,
        input::{Input, InputEvent, InputState},
        notification::Notification,
        progress::Progress,
        sidebar::{Sidebar, SidebarMenu, SidebarMenuItem},
        spinner::Spinner,
        table::{DataTable, TableEvent, TableState},
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
    px,
};
use klap_application::{
    Batch, EpisodeSource, Originals, Outcome, Progress as Advance, SecretKey, Settings,
    ThemeChoice, history, needed_space,
};
use klap_domain::{MediaKind, MediaMatch, ProviderId};
use tokio::sync::{mpsc, watch};

use crate::{
    Services,
    detail::DetailForm,
    files_table::FilesTable,
    i18n::{I18n, Language, count, text, tr, tr_with},
    library::{Entry, Filter, Library, RowState, Ticket, TrackInfo, Tracks},
    settings_page::SettingsForm,
};

actions!(
    klap,
    [
        OpenFolder,
        Rescan,
        FocusSearch,
        ToggleRow,
        FoldSeries,
        UnfoldSeries,
        RenameFiles,
        UndoLast
    ]
);

const CONTEXT: &str = "Klap";

const BATCH_DELAY: Duration = Duration::from_millis(100);

/// `Cmd` sous macOS, `Ctrl` ailleurs.
macro_rules! primary {
    ($key:literal) => {
        if cfg!(target_os = "macos") {
            concat!("cmd-", $key)
        } else {
            concat!("ctrl-", $key)
        }
    };
}

/// À appeler une fois, avant d'ouvrir la fenêtre.
pub fn init(cx: &mut App, services: &Services) {
    let settings = services.settings.load().unwrap_or_default();
    set_language(settings.ui_language.as_deref(), cx);
    cx.bind_keys([
        KeyBinding::new(primary!("o"), OpenFolder, Some(CONTEXT)),
        KeyBinding::new(primary!("r"), Rescan, Some(CONTEXT)),
        KeyBinding::new("f5", Rescan, Some(CONTEXT)),
        KeyBinding::new(primary!("f"), FocusSearch, Some(CONTEXT)),
        KeyBinding::new("space", ToggleRow, Some("DataTable")),
        KeyBinding::new("left", FoldSeries, Some("DataTable")),
        KeyBinding::new("right", UnfoldSeries, Some("DataTable")),
        KeyBinding::new(primary!("enter"), RenameFiles, Some(CONTEXT)),
        KeyBinding::new(primary!("z"), UndoLast, Some(CONTEXT)),
    ]);
}

pub fn set_language(choice: Option<&str>, cx: &mut App) {
    let language = Language::resolve(choice);
    cx.set_global(I18n::new(language));
    gpui_kit::component::set_locale(language.code());
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Files,
    History,
    Settings,
}

pub struct KlapApp {
    pub(crate) services: Services,
    pub(crate) settings: Settings,
    pub(crate) library: Entity<Library>,
    pub(crate) table: Entity<TableState<FilesTable>>,
    pub(crate) page: Page,
    /// Fichier ou série affiché dans le panneau de détail.
    pub(crate) current: Option<Entry>,
    pub(crate) detail: DetailForm,
    pub(crate) form: SettingsForm,
    pub(crate) poster: Option<(String, Arc<Image>)>,
    pub(crate) batches: Vec<Batch>,
    search: Entity<InputState>,
    focus: FocusHandle,
    folder: Option<PathBuf>,
    scanning: bool,
    renaming: bool,
    /// Copie de vidéos en cours.
    advance: Option<Advance>,
    cancel: Arc<AtomicBool>,
    reading_tracks: bool,
    tracks_task: Task<()>,
    /// Vrai tant que les noms affichés ne reflètent pas le dernier changement.
    previewing: bool,
    preview_stale: bool,
    scan_task: Task<()>,
    identify_task: Task<()>,
    preview_task: Task<()>,
    pub(crate) lookup_task: Task<()>,
    pub(crate) poster_task: Task<()>,
    _subscriptions: Vec<Subscription>,
}

impl KlapApp {
    pub fn new(services: Services, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let loaded = services.settings.load();
        let settings = loaded.clone().unwrap_or_default();
        let library = cx.new(|_| {
            let mut library = Library::default();
            library.set_rules(&settings);
            library
        });
        let delegate = FilesTable::new(cx.weak_entity(), library.clone());
        let table = cx.new(|cx| {
            TableState::new(delegate, window, cx)
                .col_movable(false)
                .col_selectable(false)
        });
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(tr(cx, "search-files")));
        let form = SettingsForm::new(&settings, &services, window, cx);
        let detail = DetailForm::new(window, cx);

        let subscriptions = vec![
            cx.subscribe(&search, |this, search, event, cx| {
                if matches!(event, InputEvent::Change) {
                    let query = search.read(cx).value();
                    this.update_library(cx, |library| library.set_query(&query));
                    this.sync_table(cx);
                }
            }),
            cx.subscribe_in(&table, window, |this, table, event, window, cx| {
                if let TableEvent::SelectRow(row) = event {
                    let entry = table.read(cx).delegate().entry(*row, cx);
                    this.show(entry, window, cx);
                }
            }),
            cx.observe_window_appearance(window, |this, window, cx| {
                this.apply_theme(window, cx);
            }),
        ];

        let this = Self {
            services,
            settings,
            library,
            table,
            page: Page::Files,
            current: None,
            detail,
            form,
            poster: None,
            batches: vec![],
            search,
            focus: cx.focus_handle(),
            folder: None,
            scanning: false,
            renaming: false,
            advance: None,
            cancel: Arc::default(),
            reading_tracks: false,
            tracks_task: Task::ready(()),
            previewing: false,
            preview_stale: false,
            scan_task: Task::ready(()),
            identify_task: Task::ready(()),
            preview_task: Task::ready(()),
            lookup_task: Task::ready(()),
            poster_task: Task::ready(()),
            _subscriptions: subscriptions,
        };
        this.apply_theme(window, cx);
        window.focus(&this.focus, cx);
        if let Err(error) = loaded {
            // Le fichier illisible reste en place jusqu'au prochain enregistrement.
            this.notify_error(error.to_string(), window, cx);
        }
        this
    }

    // --- Réglages -----------------------------------------------------------

    pub(crate) fn apply_theme(&self, window: &mut Window, cx: &mut App) {
        match self.settings.theme {
            ThemeChoice::System => Theme::sync_system_appearance(Some(window), cx),
            ThemeChoice::Light => Theme::change(ThemeMode::Light, Some(window), cx),
            ThemeChoice::Dark => Theme::change(ThemeMode::Dark, Some(window), cx),
        }
        Theme::update(cx, |theme| {
            // L'en-tête d'origine est trop pâle en sombre pour le niveau AA.
            theme.table_head_foreground = theme.muted_foreground;
            // En haut, les notifications masqueraient la recherche.
            theme.notification.placement = Anchor::BottomCenter;
            // Au-dessus de la barre du bas, qui porte le bouton « Renommer ».
            theme.notification.margins.bottom = px(72.);
        });
    }

    /// Modifie et enregistre les réglages, puis recalcule les noms.
    pub(crate) fn change_settings(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut Settings),
    ) {
        change(&mut self.settings);
        if let Err(error) = self.services.settings.save(&self.settings) {
            self.notify_error(error.to_string(), window, cx);
        }
        let settings = self.settings.clone();
        self.update_library(cx, |library| library.set_rules(&settings));
        self.refresh_preview(cx);
        cx.notify();
    }

    pub(crate) fn notify_error(&self, message: String, window: &mut Window, cx: &mut App) {
        let note = Notification::error(message)
            .title(tr(cx, "error-title"))
            .autohide(false);
        window.push_notification(note, cx);
    }

    // --- Liste --------------------------------------------------------------

    fn update_library<R>(
        &mut self,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut Library) -> R,
    ) -> R {
        self.library.update(cx, |library, cx| {
            cx.notify();
            change(library)
        })
    }

    /// Fait suivre au tableau un changement des lignes visibles.
    pub(crate) fn sync_table(&mut self, cx: &mut Context<Self>) {
        let library = self.library.read(cx);
        let row = self
            .current
            .and_then(|c| library.visible().iter().position(|&i| i == c));
        self.table.update(cx, |table, cx| {
            if row != table.selected_row() {
                match row {
                    Some(row) => table.set_selected_row(row, cx),
                    None => table.clear_selection(cx),
                }
            }
            cx.notify();
        });
        cx.notify();
    }

    fn set_page(&mut self, page: Page, cx: &mut Context<Self>) {
        self.page = page;
        if page == Page::History {
            self.load_history(cx);
        }
        cx.notify();
    }

    fn set_filter(&mut self, filter: Filter, cx: &mut Context<Self>) {
        self.set_page(Page::Files, cx);
        let current = self.current;
        let hidden = self.update_library(cx, |library| {
            library.set_filter(filter);
            current.is_some_and(|c| !library.visible().contains(&c))
        });
        if hidden {
            self.current = None;
            self.load_poster(cx);
        }
        self.sync_table(cx);
    }

    pub(crate) fn check(&mut self, index: usize, checked: bool, cx: &mut Context<Self>) {
        self.update_library(cx, |library| library.toggle(index, checked));
        self.refresh_preview(cx);
    }

    pub(crate) fn check_group(&mut self, group: usize, checked: bool, cx: &mut Context<Self>) {
        self.update_library(cx, |library| library.toggle_group(group, checked));
        self.refresh_preview(cx);
    }

    /// Replie ou déplie une série. Un épisode masqué cède la sélection à sa série.
    pub(crate) fn fold(
        &mut self,
        group: usize,
        collapsed: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.update_library(cx, |library| library.set_collapsed(group, collapsed));
        if collapsed && self.current_group(cx) == Some(group) {
            self.show(Some(Entry::Group(group)), window, cx);
        }
        self.sync_table(cx);
    }

    /// Série sélectionnée, ou celle de l'épisode sélectionné.
    pub(crate) fn current_group(&self, cx: &App) -> Option<usize> {
        match self.current? {
            Entry::Group(group) => Some(group),
            Entry::File(index) => self.library.read(cx).row(index)?.group,
        }
    }

    fn toggle_current(&mut self, cx: &mut Context<Self>) {
        let library = self.library.read(cx);
        match self.current {
            Some(Entry::Group(group)) => {
                let checked = library.group_checked(group).0 == Some(true);
                self.check_group(group, !checked, cx);
            }
            Some(Entry::File(index)) => {
                if let Some(checked) = library.row(index).map(|r| r.checked) {
                    self.check(index, !checked, cx);
                }
            }
            None => {}
        }
    }

    pub(crate) fn check_visible(&mut self, checked: bool, cx: &mut Context<Self>) {
        self.update_library(cx, |library| library.toggle_visible(checked));
        self.refresh_preview(cx);
    }

    fn prompt_folder(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, PathBuf, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let answer = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(tr(cx, "open-folder")),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(answer) = answer.await else { return };
            let _ = this.update_in(cx, |this, window, cx| match answer {
                Ok(Some(paths)) => {
                    if let Some(path) = paths.into_iter().next() {
                        then(this, path, window, cx);
                    }
                }
                Ok(None) => {}
                Err(error) => this.notify_error(error.to_string(), window, cx),
            });
        })
        .detach();
    }

    pub(crate) fn choose_library_root(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.prompt_folder(window, cx, |this, path, window, cx| {
            this.change_settings(window, cx, |s| s.library_root = Some(path));
        });
    }

    fn choose_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.prompt_folder(window, cx, Self::open_folder);
    }

    pub fn open_folder(&mut self, folder: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        // Changer la liste pendant un renommage fausserait le suivi des fichiers.
        if self.renaming {
            return;
        }
        self.page = Page::Files;
        self.folder = Some(folder.clone());
        self.scanning = true;
        self.current = None;
        self.identify_task = Task::ready(());
        self.tracks_task = Task::ready(());
        self.reading_tracks = false;
        self.preview_task = Task::ready(());
        self.previewing = false;
        self.preview_stale = false;
        self.settings.last_folder = Some(folder.clone());
        if let Err(error) = self.services.settings.save(&self.settings) {
            self.notify_error(error.to_string(), window, cx);
        }

        let scan = self.services.scan.clone();
        let root = folder.clone();
        let subfolders = self.settings.subfolders;
        let job = self
            .services
            .runtime
            .spawn_blocking(move || scan.run(&root, subfolders));
        self.scan_task = cx.spawn_in(window, async move |this, cx| {
            let result = job.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.scanning = false;
                let files = match result {
                    Ok(Ok(files)) => files,
                    Ok(Err(error)) => {
                        this.notify_error(error.to_string(), window, cx);
                        vec![]
                    }
                    Err(error) => {
                        this.notify_error(error.to_string(), window, cx);
                        vec![]
                    }
                };
                this.update_library(cx, |library| library.load(folder, files));
                this.sync_table(cx);
                this.identify_missing(cx);
                let all: Vec<usize> = (0..this.library.read(cx).rows().len()).collect();
                this.read_tracks(&all, cx);
            });
        });
        self.sync_table(cx);
    }

    // --- Pistes -------------------------------------------------------------

    /// Lit les pistes audio et les sous-titres en arrière-plan.
    fn read_tracks(&mut self, files: &[usize], cx: &mut Context<Self>) {
        let library = self.library.read(cx);
        let videos: Vec<(usize, PathBuf)> = files
            .iter()
            .filter_map(|&i| Some((i, library.row(i)?.file.path.clone())))
            .collect();
        if videos.is_empty() {
            return;
        }
        self.reading_tracks = true;
        let reader = self.services.tracks.clone();
        let (sender, mut receiver) = mpsc::unbounded_channel();
        self.services.runtime.spawn_blocking(move || {
            for (index, video) in videos {
                let info = match reader.read(&video) {
                    Ok(Some(content)) => TrackInfo::Known(Box::new(Tracks::new(content))),
                    Ok(None) => TrackInfo::Unsupported,
                    Err(error) => TrackInfo::Unreadable(error.to_string()),
                };
                // Le récepteur disparaît quand un autre dossier est ouvert.
                if sender.send((index, video, info)).is_err() {
                    break;
                }
            }
        });
        self.tracks_task = cx.spawn(async move |this, cx| {
            while let Some(first) = receiver.recv().await {
                let mut batch = vec![first];
                while let Ok(next) = receiver.try_recv() {
                    batch.push(next);
                }
                let updated = this.update(cx, |this, cx| {
                    this.update_library(cx, |library| {
                        for (index, video, info) in batch {
                            library.set_tracks(index, &video, info);
                        }
                        library.refresh();
                    });
                    this.sync_table(cx);
                });
                if updated.is_err() {
                    return;
                }
                cx.background_executor().timer(BATCH_DELAY).await;
            }
            let _ = this.update(cx, |this, cx| {
                this.reading_tracks = false;
                cx.notify();
            });
        });
    }

    fn rescan(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(folder) = self.folder.clone() {
            self.open_folder(folder, window, cx);
        }
    }

    // --- Identification -----------------------------------------------------

    /// Identifie les fichiers en attente ou en échec.
    pub(crate) fn identify_missing(&mut self, cx: &mut Context<Self>) {
        let missing: Vec<usize> = self
            .library
            .read(cx)
            .rows()
            .iter()
            .enumerate()
            .filter(|(_, row)| {
                matches!(
                    row.state,
                    RowState::Waiting | RowState::Searching | RowState::Failed(_)
                )
            })
            .map(|(index, _)| index)
            .collect();
        if !missing.is_empty() {
            self.identify_task = self.start_identification(&missing, None, cx);
        }
    }

    /// Relance l'identification de fichiers, avec une œuvre imposée ou non.
    pub(crate) fn identify_rows(
        &mut self,
        files: &[usize],
        media: Option<MediaMatch>,
        cx: &mut Context<Self>,
    ) {
        self.start_identification(files, media, cx).detach();
        self.sync_table(cx);
    }

    fn start_identification(
        &mut self,
        files: &[usize],
        media: Option<MediaMatch>,
        cx: &mut Context<Self>,
    ) -> Task<()> {
        let requests: Vec<_> = self.update_library(cx, |library| {
            let requests = files.iter().filter_map(|&i| library.begin(i)).collect();
            library.refresh();
            requests
        });
        let identify = &self.services.identify;
        let settings = self.settings.clone();
        let mut results = match media {
            Some(media) => identify.confirm_all(requests, media, settings).boxed(),
            None => identify.identify_all(requests, settings).boxed(),
        };
        let (sender, mut receiver) = mpsc::unbounded_channel::<(Ticket, Outcome)>();
        self.services.runtime.spawn(async move {
            while let Some(result) = results.next().await {
                // Le récepteur disparaît quand un autre dossier est ouvert.
                if sender.send(result).is_err() {
                    break;
                }
            }
        });
        cx.spawn(async move |this, cx| {
            while let Some(first) = receiver.recv().await {
                let mut batch = vec![first];
                while let Ok(next) = receiver.try_recv() {
                    batch.push(next);
                }
                let updated = this.update(cx, |this, cx| this.receive(batch, cx));
                if updated.is_err() {
                    break;
                }
                // Regroupe les réponses suivantes : chaque lot recalcule la liste.
                cx.background_executor().timer(BATCH_DELAY).await;
            }
        })
    }

    fn receive(&mut self, outcomes: Vec<(Ticket, Outcome)>, cx: &mut Context<Self>) {
        self.update_library(cx, |library| {
            for (ticket, outcome) in outcomes {
                library.accept(ticket, outcome);
            }
            library.refresh();
        });
        // Sans effet si l'affiche n'a pas changé.
        self.load_poster(cx);
        self.sync_table(cx);
        self.refresh_preview(cx);
    }

    /// Recalcule tous les nouveaux noms, hors du fil d'IHM.
    ///
    /// Un seul calcul à la fois : les demandes reçues entre-temps sont
    /// regroupées en un nouveau calcul, sinon une grosse liste en cours
    /// d'identification n'afficherait jamais rien.
    pub(crate) fn refresh_preview(&mut self, cx: &mut Context<Self>) {
        if self.previewing {
            self.preview_stale = true;
            return;
        }
        let snapshot = self.library.read(cx).snapshot();
        let builder = self.services.preview.clone();
        let settings = self.settings.clone();
        self.previewing = true;
        let job = self
            .services
            .runtime
            .spawn_blocking(move || snapshot.preview(&builder, &settings));
        self.preview_task = cx.spawn(async move |this, cx| {
            let targets = job.await.unwrap_or_default();
            let _ = this.update(cx, |this, cx| {
                this.previewing = false;
                this.update_library(cx, |library| {
                    for (index, target) in targets {
                        if let Some(row) = library.row_mut(index) {
                            row.target = Some(target);
                        }
                    }
                    library.refresh();
                });
                this.sync_table(cx);
                if std::mem::take(&mut this.preview_stale) {
                    this.refresh_preview(cx);
                }
            });
        });
        cx.notify();
    }

    // --- Renommage ----------------------------------------------------------

    /// Vidéo affichée dans le panneau de détail.
    pub fn current_file(&self, cx: &App) -> Option<PathBuf> {
        match self.current? {
            Entry::File(index) => Some(self.library.read(cx).row(index)?.file.path.clone()),
            Entry::Group(_) => None,
        }
    }

    /// Source de l'œuvre affichée dans le panneau de détail.
    pub fn current_provider(&self, cx: &App) -> Option<ProviderId> {
        self.current_media(self.library.read(cx))
            .map(|m| m.provider)
    }

    /// Dernier renommage de l'historique.
    pub fn last_batch(&self) -> Option<u64> {
        self.batches.last().map(|b| b.id)
    }

    /// Un traitement est en cours : les choix ne doivent plus bouger.
    pub(crate) fn is_busy(&self) -> bool {
        self.renaming
    }

    /// Dossiers de rangement des types présents : « /vidéos/Films », ou
    /// « /vidéos (Films, Séries) » s'il y en a plusieurs.
    fn destination(&self, library: &Library) -> String {
        let settings = &self.settings;
        let mut kinds = MediaKind::ALL.to_vec();
        kinds.retain(|&kind| library.count(Filter::Kind(kind)) > 0);
        let roots: HashSet<PathBuf> = kinds
            .iter()
            .map(|&kind| settings.root_for(kind, &library.root))
            .collect();
        if let (1, Some(root)) = (roots.len(), roots.iter().next()) {
            return root.display().to_string();
        }
        let root = settings.library_root.as_ref().unwrap_or(&library.root);
        let folders = kinds.iter().map(|&kind| settings.folder(kind).trim());
        let folders: Vec<_> = folders.filter(|f| !f.is_empty()).collect();
        if folders.is_empty() {
            root.display().to_string()
        } else {
            format!("{} ({})", root.display(), folders.join(", "))
        }
    }

    fn can_rename(&self, cx: &App) -> bool {
        !self.renaming
            && !self.previewing
            && !self.scanning
            // Renommer avant de connaître les pistes les laisserait toutes.
            && !(self.reading_tracks && self.library.read(cx).uses_tracks())
            && self.library.read(cx).ready_count() > 0
    }

    fn confirm_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_rename(cx) || window.has_active_dialog(cx) {
            return;
        }
        let library = self.library.read(cx);
        let ready = library.ready_count();
        let jobs = library.track_jobs();
        let title = if jobs.is_empty() {
            "confirm-title"
        } else {
            "confirm-title-tracks"
        };
        let title = tr_with(cx, title, &[("count", count(ready))]);
        let mut description = if self.settings.organize {
            let path = text(self.destination(library));
            tr_with(cx, "confirm-organize", &[("path", path)])
        } else {
            tr(cx, "confirm-in-place")
        };
        if !jobs.is_empty() {
            let removed = jobs.iter().map(|j| j.edit.remove.len()).sum();
            let tagged = jobs.iter().filter(|j| j.tags.is_some()).count();
            let originals = self.settings.originals;
            let size = needed_space(&jobs, originals);
            let tracks = tr_with(
                cx,
                "confirm-tracks",
                &[
                    ("videos", count(jobs.len())),
                    ("tags", count(tagged)),
                    ("tracks", count(removed)),
                    ("size", gigabytes(size, cx)),
                    ("originals", fate(originals)),
                ],
            );
            description = format!("{description} {tracks}").into();
        }
        let this = cx.weak_entity();
        window.open_alert_dialog(cx, move |alert, _, cx| {
            let this = this.clone();
            alert
                .title(title.clone())
                .description(description.clone())
                .ok_text(tr(cx, "rename"))
                .cancel_text(tr(cx, "cancel"))
                .show_cancel(true)
                .on_ok(move |_, window, cx| {
                    let _ = this.update(cx, |this, cx| this.rename(window, cx));
                    true
                })
        });
    }

    fn rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_rename(cx) {
            return;
        }
        let library = self.library.read(cx);
        let plan = library.ready_plan();
        let jobs = library.track_jobs();
        let process = self.services.process.clone();
        let originals = self.settings.originals;
        self.renaming = true;
        self.cancel = Arc::default();
        let cancel = self.cancel.clone();
        let (sender, receiver) = watch::channel(None);
        if !jobs.is_empty() {
            self.follow(receiver, cx);
        }
        cx.notify();
        let job = self.services.runtime.spawn_blocking(move || {
            let progress = |advance| {
                sender.send_replace(Some(advance));
            };
            process.run(&plan, &jobs, originals, &progress, &cancel)
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = job.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.renaming = false;
                this.advance = None;
                let report = match result {
                    Ok(Ok(report)) => report,
                    Ok(Err(error)) => {
                        this.notify_error(error.to_string(), window, cx);
                        return this.rescan(window, cx);
                    }
                    Err(error) => {
                        this.notify_error(error.to_string(), window, cx);
                        return this.rescan(window, cx);
                    }
                };
                let cleaned = this.update_library(cx, |library| {
                    let cleaned = library.forget_tracks(&report.cleaned);
                    library.relocate(&report.rename.moves);
                    cleaned
                });
                this.read_tracks(&cleaned, cx);
                this.refresh_preview(cx);

                if let Some((path, error)) = report.failures.first() {
                    let first = format!("{} — {error}", path.display());
                    let failures = count(report.failures.len());
                    let message = tr_with(
                        cx,
                        "tracks-failures",
                        &[("count", failures), ("first", text(first))],
                    );
                    this.notify_error(message.into(), window, cx);
                }
                if report.cancelled {
                    window.push_notification(Notification::info(tr(cx, "tracks-stopped")), cx);
                }
                if !cleaned.is_empty() {
                    let done = count(cleaned.len());
                    let message = tr_with(
                        cx,
                        "tracks-done",
                        &[("count", done), ("originals", fate(originals))],
                    );
                    window.push_notification(Notification::success(message), cx);
                }
                let report = report.rename;
                if let Some((path, error)) = report.failures.first() {
                    let first = format!("{} — {error}", path.display());
                    let message = tr_with(
                        cx,
                        "rename-failures",
                        &[
                            ("count", count(report.failures.len())),
                            ("first", text(first)),
                        ],
                    );
                    this.notify_error(message.into(), window, cx);
                }
                if !report.renamed.is_empty() {
                    let done = count(report.renamed.len());
                    let app = cx.weak_entity();
                    let note = Notification::success(tr_with(cx, "renamed", &[("count", done)]))
                        .id::<RenameFiles>()
                        .action(move |_, _, cx| {
                            let app = app.clone();
                            Button::new("undo-rename")
                                .label(tr(cx, "undo"))
                                .on_click(cx.listener(move |note, _, window, cx| {
                                    let _ = app.update(cx, |app, cx| app.undo(window, cx));
                                    note.dismiss(window, cx);
                                }))
                        });
                    window.push_notification(note, cx);
                }
            });
        })
        .detach();
    }

    /// Affiche l'avancement, au plus dix fois par seconde.
    fn follow(&mut self, mut receiver: watch::Receiver<Option<Advance>>, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            while receiver.changed().await.is_ok() {
                let advance = *receiver.borrow_and_update();
                let updated = this.update(cx, |this, cx| {
                    if this.renaming {
                        this.advance = advance;
                        cx.notify();
                    }
                });
                if updated.is_err() {
                    break;
                }
                cx.background_executor().timer(BATCH_DELAY).await;
            }
        })
        .detach();
    }

    pub(crate) fn undo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_moving() {
            return;
        }
        self.renaming = true;
        window.remove_notification::<RenameFiles>(cx);
        cx.notify();
        let undo = self.services.undo.clone();
        let job = self.services.runtime.spawn_blocking(move || undo.run());
        cx.spawn_in(window, async move |this, cx| {
            let result = job.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.renaming = false;
                match result {
                    Ok(Ok(None)) => {
                        let note = Notification::info(tr(cx, "nothing-to-undo"));
                        window.push_notification(note, cx);
                    }
                    Ok(Ok(Some(report))) => {
                        let known =
                            this.update_library(cx, |library| library.relocate(&report.moves));
                        if known && report.failures.is_empty() {
                            this.refresh_preview(cx);
                        } else {
                            this.rescan(window, cx);
                        }
                        if let Some((path, error)) = report.failures.first() {
                            let message = format!("{} — {error}", path.display());
                            this.notify_error(message, window, cx);
                        } else {
                            let restored = count(report.moves.len());
                            let message = tr_with(cx, "undone", &[("count", restored)]);
                            window.push_notification(Notification::success(message), cx);
                        }
                    }
                    Ok(Err(error)) => this.notify_error(error.to_string(), window, cx),
                    Err(error) => this.notify_error(error.to_string(), window, cx),
                }
                this.load_history(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// Refait un renommage annulé.
    pub(crate) fn redo(&mut self, batch: u64, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_moving() {
            return;
        }
        self.renaming = true;
        cx.notify();
        let redo = self.services.redo.clone();
        let job = self
            .services
            .runtime
            .spawn_blocking(move || redo.run(batch));
        cx.spawn_in(window, async move |this, cx| {
            let result = job.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.renaming = false;
                match result {
                    Ok(Ok(report)) => {
                        let report = report.unwrap_or_default();
                        let known =
                            this.update_library(cx, |library| library.relocate(&report.moves));
                        if known && report.failures.is_empty() {
                            this.refresh_preview(cx);
                        } else {
                            this.rescan(window, cx);
                        }
                        if let Some((path, error)) = report.failures.first() {
                            let first = format!("{} — {error}", path.display());
                            let failures = count(report.failures.len());
                            let message = tr_with(
                                cx,
                                "rename-failures",
                                &[("count", failures), ("first", text(first))],
                            );
                            this.notify_error(message.into(), window, cx);
                        }
                        if !report.moves.is_empty() {
                            let moved = count(report.moves.len());
                            let message = tr_with(cx, "redone", &[("count", moved)]);
                            window.push_notification(Notification::success(message), cx);
                        }
                    }
                    Ok(Err(error)) => this.notify_error(error.to_string(), window, cx),
                    Err(error) => this.notify_error(error.to_string(), window, cx),
                }
                this.load_history(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// Vrai pendant une analyse ou un renommage : aucun fichier ne doit bouger.
    pub(crate) fn is_moving(&self) -> bool {
        self.renaming || self.scanning
    }

    fn load_history(&mut self, cx: &mut Context<Self>) {
        let journal = self.services.journal.clone();
        let job = self
            .services
            .runtime
            .spawn_blocking(move || journal.read().map(history));
        cx.spawn(async move |this, cx| {
            let Ok(Ok(batches)) = job.await else { return };
            let _ = this.update(cx, |this, cx| {
                this.batches = batches;
                cx.notify();
            });
        })
        .detach();
    }

    // --- Rendu --------------------------------------------------------------

    fn render_sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let library = self.library.read(cx);
        let filters = [
            (Filter::All, "nav-all", IconName::LayoutDashboard),
            (Filter::Kind(MediaKind::Movie), "nav-movies", IconName::Play),
            (
                Filter::Kind(MediaKind::Series),
                "nav-series",
                IconName::GalleryVerticalEnd,
            ),
            (Filter::Kind(MediaKind::Anime), "nav-animes", IconName::Star),
            (Filter::Review, "nav-review", IconName::TriangleAlert),
        ];
        let mut menu = SidebarMenu::new();
        for (filter, key, icon) in filters {
            let total = library.count(filter);
            menu = menu.child(
                SidebarMenuItem::new(tr(cx, key))
                    .id(key)
                    .icon(icon)
                    .active(self.page == Page::Files && library.filter() == filter)
                    .suffix(move |_, cx| {
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .when(total > 0, |this| this.child(total.to_string()))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| this.set_filter(filter, cx))),
            );
        }
        for (page, key, icon) in [
            (Page::History, "nav-history", IconName::Undo2),
            (Page::Settings, "nav-settings", IconName::Settings),
        ] {
            menu = menu.child(
                SidebarMenuItem::new(tr(cx, key))
                    .id(key)
                    .icon(icon)
                    .active(self.page == page)
                    .on_click(cx.listener(move |this, _, _, cx| this.set_page(page, cx))),
            );
        }
        Sidebar::new("navigation")
            .collapsible(false)
            .w(px(210.))
            .child(menu)
    }

    fn render_toolbar(&self, cx: &mut Context<Self>) -> Div {
        let folder: SharedString = match &self.folder {
            Some(folder) => folder.display().to_string().into(),
            None => tr(cx, "no-folder"),
        };
        let busy = self.scanning || self.renaming;
        let actions = h_flex()
            .gap_2()
            .items_center()
            .child(
                Button::new("open-folder")
                    .icon(IconName::FolderOpen)
                    .label(tr(cx, "open-folder"))
                    .on_click(cx.listener(|this, _, window, cx| this.choose_folder(window, cx))),
            )
            .child(
                Button::new("rescan")
                    .ghost()
                    .icon(IconName::RefreshCw)
                    .tooltip(tr(cx, "rescan"))
                    .accessibility_label(tr(cx, "rescan"))
                    .disabled(busy)
                    .on_click(cx.listener(|this, _, window, cx| this.rescan(window, cx))),
            )
            .child(div().flex_1())
            .child(
                div().w(px(260.)).min_w_0().child(
                    Input::new(&self.search)
                        .aria_label(tr(cx, "search-files"))
                        .prefix(Icon::new(IconName::Search).small())
                        .cleanable(true),
                ),
            );
        let place = h_flex()
            .gap_3()
            .items_center()
            .text_sm()
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_color(cx.theme().muted_foreground)
                    .child(folder),
            )
            .child(
                div().flex_shrink_0().child(
                    Checkbox::new("subfolders")
                        .label(tr(cx, "subfolders"))
                        .checked(self.settings.subfolders)
                        .disabled(busy)
                        .on_change(cx.listener(|this, checked: &bool, window, cx| {
                            let subfolders = *checked;
                            this.change_settings(window, cx, |s| s.subfolders = subfolders);
                            this.rescan(window, cx);
                        })),
                ),
            );
        v_flex().gap_2().px_4().py_3().child(actions).child(place)
    }

    fn render_key_notice(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let used = MediaKind::ALL.map(|kind| self.settings.source(kind));
        (used.contains(&EpisodeSource::Tmdb)
            && self.services.secrets.get(SecretKey::Tmdb).is_none())
        .then(|| {
            h_flex()
                .mx_4()
                .mb_3()
                .gap_3()
                .items_center()
                .child(
                    div().flex_1().child(
                        Alert::warning("key-missing", tr(cx, "key-missing-text"))
                            .title(tr(cx, "key-missing-title")),
                    ),
                )
                .child(
                    Button::new("add-key")
                        .label(tr(cx, "key-missing-action"))
                        .on_click(cx.listener(|this, _, _, cx| this.set_page(Page::Settings, cx))),
                )
                .into_any_element()
        })
    }

    fn render_welcome(&self, cx: &mut Context<Self>) -> AnyElement {
        let last = self.settings.last_folder.clone();
        Empty::new()
            .size_full()
            .header(
                EmptyHeader::new()
                    .media(EmptyMedia::new().child(Icon::new(IconName::FolderOpen).size_8()))
                    .title(EmptyTitle::new().child(tr(cx, "welcome-title")))
                    .description(EmptyDescription::new().child(tr(cx, "welcome-text"))),
            )
            .content(
                EmptyContent::new().child(
                    h_flex()
                        .gap_2()
                        .justify_center()
                        .child(
                            Button::new("welcome-open")
                                .primary()
                                .icon(IconName::FolderOpen)
                                .label(tr(cx, "open-folder"))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.choose_folder(window, cx);
                                })),
                        )
                        .when_some(last, |this, last| {
                            let name = last.file_name().unwrap_or(last.as_os_str());
                            let name = text(name.to_string_lossy());
                            this.child(
                                Button::new("welcome-resume")
                                    .label(tr_with(cx, "resume-folder", &[("name", name)]))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.open_folder(last.clone(), window, cx);
                                    })),
                            )
                        }),
                ),
            )
            .into_any_element()
    }

    fn render_files(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if self.folder.is_none() {
            return self.render_welcome(cx);
        }
        let list = if self.scanning {
            v_flex()
                .size_full()
                .items_center()
                .justify_center()
                .gap_3()
                .child(Spinner::new())
                .child(tr(cx, "scanning"))
                .into_any_element()
        } else {
            DataTable::new(&self.table)
                .accessibility_label(tr(cx, "files-table"))
                .bordered(false)
                .into_any_element()
        };
        h_flex()
            .size_full()
            .items_start()
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .child(self.render_toolbar(cx))
                    .children(self.render_key_notice(cx))
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .border_t_1()
                            .border_color(cx.theme().border)
                            .child(list),
                    )
                    .child(self.render_footer(cx)),
            )
            .child(self.render_detail(window, cx))
            .into_any_element()
    }

    fn render_footer(&self, cx: &mut Context<Self>) -> Div {
        let library = self.library.read(cx);
        let organize = self.settings.organize;
        let hint = if organize {
            let path = text(self.destination(library));
            tr_with(cx, "organize-into", &[("path", path)])
        } else {
            tr(cx, "organize-off")
        };
        let progress = library.progress();
        let ready = tr_with(cx, "selected", &[("count", count(library.ready_count()))]);
        v_flex()
            .border_t_1()
            .border_color(cx.theme().border)
            .when_some(
                progress.filter(|_| !self.scanning),
                |this, (done, total)| {
                    #[allow(clippy::cast_precision_loss)]
                    let percent = done as f32 * 100. / total as f32;
                    let label = tr_with(
                        cx,
                        "progress",
                        &[("done", count(done)), ("total", count(total))],
                    );
                    this.child(
                        h_flex()
                            .px_4()
                            .pt_3()
                            .gap_3()
                            .text_sm()
                            .child(div().flex_shrink_0().child(label))
                            .child(Progress::new("identify-progress").value(percent)),
                    )
                },
            )
            .when_some(self.advance, |this, advance| {
                let label = tr_with(
                    cx,
                    "tracks-progress",
                    &[
                        ("done", count(advance.done + 1)),
                        ("total", count(advance.total)),
                    ],
                );
                let stopping = self.cancel.load(Ordering::Relaxed);
                this.child(
                    h_flex()
                        .px_4()
                        .pt_3()
                        .gap_3()
                        .items_center()
                        .text_sm()
                        .child(div().flex_shrink_0().child(label))
                        .child(Progress::new("tracks-progress").value(advance.fraction * 100.))
                        .child(
                            Button::new("stop")
                                .small()
                                .label(tr(cx, "stop"))
                                .disabled(stopping)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.cancel.store(true, Ordering::Relaxed);
                                    cx.notify();
                                })),
                        ),
                )
            })
            .child(
                h_flex()
                    .px_4()
                    .py_3()
                    .gap_3()
                    .items_center()
                    // Fenêtre étroite : le bouton passe sous la case.
                    .flex_wrap()
                    .child(
                        h_flex()
                            .flex_1()
                            .flex_basis(px(240.))
                            .min_w_0()
                            .gap_3()
                            .items_center()
                            .child(
                                Checkbox::new("organize")
                                    .label(tr(cx, "organize"))
                                    .checked(organize)
                                    .on_change(cx.listener(|this, checked: &bool, window, cx| {
                                        let organize = *checked;
                                        this.change_settings(window, cx, |s| s.organize = organize);
                                    })),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_sm()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(hint),
                            ),
                    )
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .ml_auto()
                            .gap_3()
                            .items_center()
                            .child(div().text_sm().child(ready))
                            .child(
                                Button::new("rename")
                                    .primary()
                                    .label(tr(cx, "rename"))
                                    .loading(self.renaming)
                                    .disabled(!self.can_rename(cx))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.confirm_rename(window, cx)
                                    })),
                            ),
                    ),
            )
    }
}

/// Fermer la fenêtre abandonne la vidéo en cours ; l'original reste en place.
impl Drop for KlapApp {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

/// Taille lisible, avec une décimale : « 2,4 ».
/// Variante de texte selon le sort des originaux.
fn fate(originals: Originals) -> FluentValue<'static> {
    text(match originals {
        Originals::Delete => "delete",
        Originals::Trash => "trash",
    })
}

fn gigabytes(size: u64, cx: &App) -> FluentValue<'static> {
    let tenths = size.div_ceil(100_000_000);
    let comma = tr(cx, "decimal-separator");
    text(format!("{}{comma}{}", tenths / 10, tenths % 10))
}

impl Render for KlapApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = match self.page {
            Page::Files => self.render_files(window, cx),
            Page::History => self.render_history(cx).into_any_element(),
            Page::Settings => self.render_settings(cx).into_any_element(),
        };
        v_flex()
            .id("klap")
            .size_full()
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .on_action(cx.listener(|this, _: &OpenFolder, window, cx| {
                this.choose_folder(window, cx);
            }))
            .on_action(cx.listener(|this, _: &Rescan, window, cx| this.rescan(window, cx)))
            .on_action(cx.listener(|this, _: &RenameFiles, window, cx| {
                this.confirm_rename(window, cx);
            }))
            .on_action(cx.listener(|this, _: &UndoLast, window, cx| this.undo(window, cx)))
            .on_action(cx.listener(|this, _: &FocusSearch, window, cx| {
                if this.page == Page::Files && this.folder.is_some() {
                    let focus = this.search.focus_handle(cx);
                    window.focus(&focus, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &ToggleRow, _, cx| this.toggle_current(cx)))
            .on_action(cx.listener(|this, _: &FoldSeries, window, cx| {
                if let Some(group) = this.current_group(cx) {
                    this.fold(group, true, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &UnfoldSeries, window, cx| {
                if let Some(Entry::Group(group)) = this.current {
                    this.fold(group, false, window, cx);
                }
            }))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                if let Some(folder) = paths.paths().iter().find(|p| p.is_dir()) {
                    this.open_folder(folder.clone(), window, cx);
                }
            }))
            .child(TitleBar::new().child(div().text_sm().font_semibold().child("Klap")))
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .items_start()
                    .child(self.render_sidebar(cx))
                    .child(div().flex_1().min_w_0().h_full().child(content)),
            )
    }
}
