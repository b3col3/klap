//! Parcours de l'interface réelle dans une fenêtre hors écran, sur de vrais
//! fichiers temporaires et des sources simulées.
//!
//! `KLAP_SCREENSHOTS=dossier` enregistre une image par étape.

#[cfg(target_os = "windows")]
fn main() {
    println!("skipped: no headless renderer on Windows");
}

#[cfg(not(target_os = "windows"))]
fn main() {
    screens::run();
}

#[cfg(not(target_os = "windows"))]
mod screens {
    use std::{
        env, fs,
        path::{Path, PathBuf},
        sync::{
            Arc, Mutex,
            atomic::{AtomicBool, Ordering},
        },
        thread,
        time::{Duration, Instant},
    };

    use async_trait::async_trait;
    use gpui_kit::{
        AnyWindowHandle, App, AppContext as _, Bounds, Entity, HeadlessAppContext, MouseMoveEvent,
        PlatformInput, ScrollDelta, ScrollEvent, Window, WindowBounds, WindowOptions, px, size,
        test::TestWindowExt as _,
    };
    use klap_application::{
        AppMenu, ApplyRenamePlan, BuildRenamePlan, IdentifyMedia, ImageFetcher, MenuState,
        MetadataProvider, Originals, PortError, ProcessVideos, ProviderError, Providers,
        RedoRename, ScanLibrary, SearchQuery, SecretKey, SecretStore, Settings, SettingsStore,
        ThemeChoice, TitleLanguage, TrackReader, TrackWriter, Trash, UndoRename,
    };
    use klap_domain::{Episode, Language, MediaKind, MediaMatch, ProviderId, TrackEdit, VideoTags};
    use klap_infrastructure::{DiskMover, DiskScanner, FileJournal, HunchParser, Matroska};
    use klap_ui::{KlapApp, Services};

    const FILES: [&str; 12] = [
        "Dune.2021.MULTi.2160p.WEB-DL.H265-XYZ.mkv",
        "Dune.2021.MULTi.2160p.WEB-DL.H265-XYZ.fr.srt",
        "The.Matrix.1999.1080p.BluRay.x264-GROUP.mkv",
        "Dark/Saison 1/dark.s01e01.mkv",
        "Dark/Saison 1/dark.s01e02.mkv",
        "[SubsPlease] Sousou no Frieren - 12 (1080p) [ABCD1234].mkv",
        "[SubsPlease] Sousou no Frieren - 13 (1080p) [ABCD1234].mkv",
        "Shameless.S01E01.mkv",
        "video sans titre connu.mkv",
        "Arcane.S01E01.mkv",
        "Shameless.S01E02.mkv",
        "Shameless.S01E03.mkv",
    ];

    /// Abscisses des panneaux qui défilent.
    const SETTINGS: f32 = 1200.;
    const DETAIL: f32 = 1200.;

    struct Catalogue(ProviderId);

    fn media(
        id: ProviderId,
        title: &str,
        kind: MediaKind,
        year: i32,
        aliases: &[&str],
    ) -> MediaMatch {
        MediaMatch {
            provider: id,
            id: format!("{title}{year}"),
            kind,
            title: title.into(),
            original_title: aliases.first().map(|a| (*a).into()),
            aliases: aliases.iter().map(|a| (*a).into()).collect(),
            year: Some(year),
            overview: Some(
                "Un résumé assez long pour vérifier que le texte passe à la ligne sans déborder \
                 du panneau et reste lisible, puis se coupe proprement après quelques lignes."
                    .into(),
            ),
            poster_url: (title == "Shameless").then(|| "affiche".into()),
            links: klap_domain::Links::default(),
        }
    }

    #[async_trait]
    impl MetadataProvider for Catalogue {
        fn id(&self) -> ProviderId {
            self.0
        }

        async fn search(&self, query: &SearchQuery) -> Result<Vec<MediaMatch>, ProviderError> {
            use MediaKind::{Anime, Movie, Series};
            let known = [
                media(self.0, "Dune", Movie, 2021, &["Dune: Part One"]),
                media(self.0, "Dune", Movie, 1984, &[]),
                media(self.0, "Matrix", Movie, 1999, &["The Matrix"]),
                media(self.0, "Dark", Series, 2017, &[]),
                media(self.0, "Shameless", Series, 2004, &[]),
                media(self.0, "Shameless US", Series, 2011, &["Shameless"]),
                media(self.0, "Arcane", Series, 2021, &[]),
                media(self.0, "Frieren", Anime, 2023, &["Sousou no Frieren"]),
            ];
            let wanted = query.title.to_lowercase();
            Ok(known
                .into_iter()
                .filter(|m| (m.kind == Movie) == (query.kind == Movie))
                .filter(|m| m.all_titles().any(|t| t.to_lowercase().contains(&wanted)))
                .collect())
        }

        async fn episodes(
            &self,
            media: &MediaMatch,
            _: TitleLanguage,
        ) -> Result<Vec<Episode>, ProviderError> {
            let count = if media.kind == MediaKind::Anime {
                28
            } else {
                10
            };
            Ok((1..=count)
                .map(|number| Episode {
                    season: 1,
                    number,
                    absolute: None,
                    title: Some(format!("Titre de l'épisode {number}")),
                    id: None,
                    aired: None,
                })
                .collect())
        }

        /// Seule la série « Dark » existe dans les deux catalogues.
        async fn equivalent(
            &self,
            work: &MediaMatch,
            _: TitleLanguage,
        ) -> Result<Option<MediaMatch>, ProviderError> {
            let found = MediaMatch {
                provider: self.0,
                ..work.clone()
            };
            Ok(Some(found).filter(|m| m.title == "Dark"))
        }
    }

    struct Memory(Mutex<Settings>);

    impl SettingsStore for Memory {
        fn load(&self) -> Result<Settings, PortError> {
            Ok(self.0.lock().unwrap().clone())
        }
        fn save(&self, settings: &Settings) -> Result<(), PortError> {
            *self.0.lock().unwrap() = settings.clone();
            Ok(())
        }
    }

    struct NoSecret;

    impl SecretStore for NoSecret {
        fn get(&self, key: SecretKey) -> Option<String> {
            (key == SecretKey::Tmdb && env::var_os("KLAP_NO_KEY").is_none()).then(|| "clé".into())
        }
        fn set(&self, _: SecretKey, _: Option<&str>) -> Result<(), PortError> {
            Ok(())
        }
    }

    struct NoImage;

    #[async_trait]
    impl ImageFetcher for NoImage {
        async fn fetch(&self, _: &str) -> Option<Vec<u8>> {
            Some(include_bytes!("../../../packaging/icon-256.png").to_vec())
        }
    }

    /// Réécrit de vraies vidéos, ou attend à mi-chemin si `hold` est levé.
    #[derive(Default)]
    struct Writer {
        hold: AtomicBool,
    }

    impl TrackWriter for Writer {
        fn write(
            &self,
            source: &Path,
            output: &Path,
            edit: &TrackEdit,
            tags: Option<&VideoTags>,
            progress: &dyn Fn(f32) -> bool,
        ) -> Result<(), PortError> {
            while self.hold.load(Ordering::Relaxed) {
                if !progress(0.4) {
                    return Err(PortError::new("stopped"));
                }
                thread::sleep(Duration::from_millis(5));
            }
            Matroska.write(source, output, edit, tags, progress)
        }
        fn discard(&self, output: &Path) {
            Matroska.discard(output);
        }
    }

    /// Corbeille simulée : la vraie est celle de l'utilisateur.
    struct Bin(PathBuf);

    impl Trash for Bin {
        fn send(&self, path: &Path) -> Result<(), PortError> {
            fs::create_dir_all(&self.0).unwrap();
            fs::rename(path, self.0.join(path.file_name().unwrap())).map_err(PortError::new)
        }
        fn delete(&self, path: &Path) -> Result<(), PortError> {
            fs::remove_file(path).map_err(PortError::new)
        }
    }

    struct Menu(Mutex<MenuState>);

    impl AppMenu for Menu {
        fn state(&self) -> MenuState {
            *self.0.lock().unwrap()
        }

        fn install(&self) -> Result<(), PortError> {
            *self.0.lock().unwrap() = MenuState::Installed;
            Ok(())
        }

        fn remove(&self) -> Result<(), PortError> {
            *self.0.lock().unwrap() = MenuState::Absent;
            Ok(())
        }
    }

    struct Session {
        writer: Arc<Writer>,
        cx: HeadlessAppContext,
        window: AnyWindowHandle,
        app: Entity<KlapApp>,
        settings: Arc<Memory>,
        step: usize,
    }

    impl Session {
        fn open(runtime: &tokio::runtime::Runtime, data: &Path, settings: &Arc<Memory>) -> Self {
            Self::open_sized(runtime, data, settings, 1360., MenuState::Unavailable)
        }

        fn open_sized(
            runtime: &tokio::runtime::Runtime,
            data: &Path,
            settings: &Arc<Memory>,
            width: f32,
            menu: MenuState,
        ) -> Self {
            let mut cx = HeadlessAppContext::with_platform(
                gpui_kit::platform::current_platform(true).text_system(),
                Arc::new(gpui_kit::assets::Assets),
                gpui_kit::platform::current_headless_renderer,
            );
            cx.allow_parking();
            let provider = |id| Arc::new(Catalogue(id)) as Arc<dyn MetadataProvider>;
            let mover = Arc::new(DiskMover);
            let journal = Arc::new(FileJournal::new(data.join("journal.jsonl")));
            let writer = Arc::new(Writer::default());
            let services = Services {
                runtime: runtime.handle().clone(),
                scan: Arc::new(ScanLibrary::new(
                    Arc::new(DiskScanner),
                    Arc::new(HunchParser),
                )),
                identify: IdentifyMedia::new(Providers {
                    tmdb: provider(ProviderId::Tmdb),
                    tvdb: provider(ProviderId::Tvdb),
                    anilist: provider(ProviderId::AniList),
                }),
                preview: BuildRenamePlan::new(mover.clone()),
                tracks: Arc::new(Matroska),
                process: ProcessVideos::new(
                    mover.clone(),
                    writer.clone(),
                    Arc::new(Bin(data.join("corbeille"))),
                    ApplyRenamePlan::new(mover.clone(), journal.clone()),
                ),
                undo: UndoRename::new(mover.clone(), journal.clone()),
                redo: RedoRename::new(mover, journal.clone()),
                journal,
                settings: settings.clone(),
                secrets: Arc::new(NoSecret),
                images: Arc::new(NoImage),
                menu: Arc::new(Menu(Mutex::new(menu))),
            };
            let opening = cx.update(|cx| {
                gpui_kit::init(cx);
                klap_ui::init(cx, &services);
                let options = WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds {
                        origin: gpui_kit::Point::default(),
                        size: size(px(width), px(820.)),
                    })),
                    focus: true,
                    show: false,
                    ..WindowOptions::default()
                };
                gpui_kit::open_window(options, cx, move |window, cx| {
                    cx.new(|cx| KlapApp::new(services, window, cx))
                })
            });
            cx.run_until_parked();
            let (window, app) = ready(opening);
            Self {
                writer,
                cx,
                window,
                app,
                settings: settings.clone(),
                step: 0,
            }
        }

        fn update<R>(&mut self, f: impl FnOnce(&mut Window, &mut App) -> R) -> R {
            let result = self
                .cx
                .update_window(self.window, |_, window, cx| {
                    window.render_frame(cx);
                    f(window, cx)
                })
                .unwrap();
            self.cx.run_until_parked();
            result
        }

        fn click(&mut self, id: impl Into<gpui_kit::ElementId>) {
            let id = id.into();
            self.update(|window, cx| window.click(id, cx));
        }

        /// Fait défiler le panneau situé à l'abscisse `x` jusqu'à l'élément, puis
        /// clique dessus.
        fn click_in(&mut self, x: f32, id: impl Into<gpui_kit::ElementId>) {
            let id = id.into();
            for step in 0..80 {
                let shown = self.update(|window, _| {
                    window.find(id.clone()).visible()
                        && window.find(id.clone()).bounds().bottom()
                            < window.viewport_size().height - px(8.)
                });
                if shown {
                    self.update(|window, cx| window.click(id, cx));
                    return;
                }
                // Vers le bas, puis en remontant si l'élément est plus haut.
                let distance = if step < 40 { -100. } else { 100. };
                let delta = ScrollDelta::Pixels(gpui_kit::point(px(0.), px(distance)));
                self.update(|window, cx| {
                    let position = gpui_kit::point(px(x), px(400.));
                    window.dispatch_event(
                        PlatformInput::MouseMove(MouseMoveEvent {
                            position,
                            ..MouseMoveEvent::default()
                        }),
                        cx,
                    );
                    window.dispatch_event(
                        PlatformInput::Scroll(ScrollEvent {
                            position,
                            delta,
                            ..ScrollEvent::default()
                        }),
                        cx,
                    );
                });
            }
            panic!("{id:?} cannot be reached");
        }

        /// Onglet du panneau de détail : 0 pour la recherche, 1 pour les pistes.
        fn open_tab(&mut self, tab: usize) {
            self.update(|window, cx| window.within("detail-tabs").click(tab, cx));
            self.settle(50);
        }

        fn press(&mut self, key: &str) {
            self.update(|window, cx| window.press(key, cx));
        }

        fn shows(&mut self, id: &'static str) -> bool {
            self.update(|window, _| window.try_find(id).is_some())
        }

        fn select(&mut self, row: usize) {
            self.update(|window, cx| window.click(("file", row), cx));
        }

        fn shows_row(&mut self, row: usize) -> bool {
            self.update(|window, _| window.try_find(("file", row)).is_some())
        }

        /// Retient une proposition du panneau de détail.
        fn choose(&mut self, proposal: usize) {
            self.click_in(DETAIL, ("choose", proposal));
            self.settle(300);
            self.wait_enabled("rename");
        }

        fn navigate(&mut self, id: &'static str) {
            let id = (gpui_kit::ElementId::from(id), "0");
            self.update(|window, cx| window.within(id).click("sidebar-item", cx));
        }

        /// Laisse travailler le disque et les sources jusqu'à la condition voulue.
        fn wait(&mut self, what: &str, mut done: impl FnMut() -> bool) {
            let limit = Instant::now() + Duration::from_secs(10);
            while !done() {
                assert!(Instant::now() < limit, "timeout: {what}");
                self.settle(20);
            }
            self.settle(150);
        }

        fn settle(&mut self, milliseconds: u64) {
            thread::sleep(Duration::from_millis(milliseconds));
            self.cx.advance_clock(Duration::from_millis(milliseconds));
            self.cx.run_until_parked();
        }

        fn wait_enabled(&mut self, id: &'static str) {
            let limit = Instant::now() + Duration::from_secs(10);
            while self.update(|window, _| window.find(id).disabled()) == Some(true) {
                assert!(Instant::now() < limit, "timeout: {id} is still disabled");
                self.settle(20);
            }
        }

        fn capture(&mut self, name: &str) {
            self.settle(400);
            self.update(|_, _| {});
            let image = self.cx.capture_screenshot(self.window).unwrap();
            self.step += 1;
            if let Some(dir) = env::var_os("KLAP_SCREENSHOTS") {
                fs::create_dir_all(&dir).unwrap();
                let file = PathBuf::from(dir).join(format!("{:02}-{name}.png", self.step));
                image.save(file).unwrap();
            }
        }
    }

    fn ready<T: 'static>(task: gpui_kit::Task<gpui_kit::Result<T>>) -> T {
        let mut task = std::pin::pin!(task);
        let mut context = std::task::Context::from_waker(std::task::Waker::noop());
        match task.as_mut().poll(&mut context) {
            std::task::Poll::Ready(output) => output.unwrap(),
            std::task::Poll::Pending => panic!("the window did not open"),
        }
    }

    pub fn run() {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("Videos");
        for name in FILES {
            let path = root.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, name).unwrap();
        }
        let settings = Arc::new(Memory(Mutex::new(Settings {
            ui_language: Some("fr".into()),
            subfolders: true,
            theme: ThemeChoice::Light,
            ..Settings::default()
        })));
        let mut s = Session::open(&runtime, dir.path(), &settings);
        s.capture("accueil");

        let app = s.app.clone();
        let folder = root.clone();
        s.update(|window, cx| app.update(cx, |app, cx| app.open_folder(folder, window, cx)));
        s.settle(100);
        s.wait_enabled("rename");
        s.capture("liste");

        // Ligne 0 : Arcane. Ligne 1 : la série Dark, suivie de ses épisodes.
        s.select(2);
        s.capture("detail");
        let provider = |s: &mut Session| {
            let app = s.app.clone();
            s.update(|_, cx| app.read(cx).current_provider(cx))
        };
        assert_eq!(provider(&mut s), Some(ProviderId::Tmdb));
        s.click_in(DETAIL, "switch-source");
        s.settle(400);
        assert_eq!(provider(&mut s), Some(ProviderId::Tvdb));
        s.capture("source-tvdb");
        // Arcane n'a pas d'équivalent : son choix est conservé.
        s.select(0);
        s.click_in(DETAIL, "switch-source");
        s.settle(400);
        assert_eq!(provider(&mut s), Some(ProviderId::Tmdb));
        s.capture("source-sans-lien");
        s.select(2);

        s.click("organize");
        assert!(!s.settings.load().unwrap().organize);
        s.settle(100);
        s.capture("sans-ranger");
        s.click("organize");
        s.settle(100);

        s.navigate("nav-review");
        s.capture("a-verifier");

        // Un seul choix pour les trois épisodes de la série ambiguë.
        s.select(0);
        assert!(!s.shows("whole-series"));
        s.capture("serie");
        // La fiche : ouvrir, fermer au clavier, rouvrir, choisir.
        s.click_in(DETAIL, ("sheet", 0_usize));
        s.settle(500);
        s.capture("fiche");
        assert!(s.shows("sheet-choose"));
        s.press("escape");
        s.settle(500);
        assert!(!s.shows("sheet-choose"), "escape closes the sheet");
        assert_eq!(provider(&mut s), None, "looking is not choosing");
        s.click_in(DETAIL, ("sheet", 0_usize));
        s.settle(500);
        s.click("sheet-choose");
        s.settle(500);
        s.navigate("nav-all");
        s.wait_enabled("rename");
        assert_eq!(provider(&mut s), Some(ProviderId::Tmdb));
        assert!(!s.shows("sheet-choose"));
        s.click_in(DETAIL, ("sheet", 0_usize));
        s.settle(500);
        assert!(
            s.shows("sheet-close") && !s.shows("sheet-choose"),
            "already chosen"
        );
        s.click("sheet-close");
        s.settle(500);
        s.navigate("nav-all");
        s.capture("serie-choisie");

        // Une exception sur le troisième épisode.
        s.select(8);
        s.click("whole-series");
        s.choose(1);
        s.capture("exception");

        // Au clavier : un épisode replie sa série, qui se déplie ensuite.
        assert!(s.shows_row(13));
        s.press("left");
        assert!(!s.shows_row(11), "three episodes are hidden");
        s.capture("repliee");
        s.press("right");
        assert!(s.shows_row(13));

        // Au clavier seul : ouvrir, renoncer, rouvrir, valider.
        s.press(if cfg!(target_os = "macos") {
            "cmd-enter"
        } else {
            "ctrl-enter"
        });
        assert!(s.shows("ok"), "the shortcut opens the confirmation");
        s.press("escape");
        s.settle(500);
        assert!(!s.shows("ok"), "escape closes the confirmation");
        s.click("rename");
        s.settle(500);
        s.capture("confirmation");
        s.press("tab");
        let focused = s.update(|window, _| window.find("ok").focused());
        assert_eq!(focused, Some(true), "tab goes from cancel to rename");
        s.press("enter");
        let renamed = root.join("Films/Matrix (1999).mkv");
        s.wait("rename", || renamed.exists());
        assert!(root.join("Films/Dune (2021).fr.srt").exists());
        assert!(
            root.join("Animes/Frieren/Saison 01/Frieren - S01-E12 - Titre de l'épisode 12.mkv")
                .exists()
        );
        assert!(
            root.join("video sans titre connu.mkv").exists(),
            "doubtful files stay put"
        );
        let episode = |series: &str, n: u32| {
            let name = format!("{series} - S01-E{n:02} - Titre de l'épisode {n}.mkv");
            root.join("Séries")
                .join(series)
                .join("Saison 01")
                .join(name)
                .exists()
        };
        assert!(episode("Shameless", 1) && episode("Shameless", 2));
        assert!(episode("Shameless US", 3), "the exception is kept");
        s.capture("renomme");

        s.navigate("nav-history");
        s.settle(200);
        s.capture("historique");
        s.click("undo-last");
        let original = root.join(FILES[2]);
        s.wait("undo", || original.exists());
        for name in FILES {
            assert_eq!(fs::read_to_string(root.join(name)).unwrap(), name);
        }
        assert!(!renamed.parent().unwrap().exists());
        s.capture("annule");
        let batch = |s: &mut Session| {
            let app = s.app.clone();
            s.update(|_, cx| app.read(cx).last_batch())
        };
        let undone = batch(&mut s).unwrap();
        s.click(("redo", undone));
        s.wait("redo", || renamed.exists());
        assert!(!original.exists() && episode("Shameless US", 3));
        s.capture("retabli");
        assert_ne!(batch(&mut s), Some(undone), "a new batch, to undo again");
        s.click("undo-last");
        s.wait("undo again", || original.exists());
        for name in FILES {
            assert_eq!(fs::read_to_string(root.join(name)).unwrap(), name);
        }

        s.navigate("nav-settings");
        s.capture("reglages");
        s.click_in(SETTINGS, "write-tags");
        assert!(!s.settings.load().unwrap().write_tags);
        s.click_in(SETTINGS, "write-tags");
        s.capture("reglages-dossiers");
        {
            let mut settings = s.settings.0.lock().unwrap();
            settings.theme = ThemeChoice::Dark;
            // Deux films du même nom se distinguent par leur année.
            settings.movie_template = "{title}< ({year})>".into();
        }
        let mut s = Session::open(&runtime, dir.path(), &s.settings);
        s.navigate("nav-settings");
        s.capture("reglages-sombre");
        let (app, folder) = (s.app.clone(), root.clone());
        s.update(|window, cx| app.update(cx, |app, cx| app.open_folder(folder, window, cx)));
        s.settle(100);
        s.wait_enabled("rename");
        s.select(1);
        s.capture("liste-sombre");
        split_a_series_into_films(&mut s, dir.path());
        include_subfolders(&runtime, dir.path());
        join_the_menu(&runtime, dir.path(), &s.settings);
        choose_tracks(&runtime, dir.path());
        measure_large_folder(&mut s, dir.path());
        println!("screens: ok ({} steps)", s.step);
    }

    /// Deux films numérotés passent pour une série : en « Film », chacun se
    /// choisit seul.
    fn split_a_series_into_films(s: &mut Session, dir: &Path) {
        let root = dir.join("films");
        fs::create_dir_all(&root).unwrap();
        for name in ["Dune 01.mkv", "Dune 02.mkv"] {
            fs::write(root.join(name), name).unwrap();
        }
        let (app, folder) = (s.app.clone(), root.clone());
        s.update(|window, cx| app.update(cx, |app, cx| app.open_folder(folder, window, cx)));
        s.settle(400);
        assert!(s.shows_row(2), "one series and two episodes");

        let kind = |s: &mut Session, name: &'static str| {
            s.click(name);
            s.settle(400);
        };
        s.select(0);
        kind(s, "Anime");
        s.capture("aucun-anime");
        kind(s, "Film");
        assert!(!s.shows_row(2), "films are not grouped");
        kind(s, "Série");
        s.select(1);
        kind(s, "Série");
        assert!(s.shows_row(2), "the series is back");
        s.select(0);
        kind(s, "Film");

        s.select(0);
        s.choose(0);
        s.select(1);
        assert!(!s.shows("whole-series"));
        s.choose(1);
        s.capture("films-separes");
        s.click("rename");
        s.settle(500);
        s.click("ok");
        let film = |year: u32| root.join(format!("Dune ({year}).mkv"));
        s.wait("films", || film(2021).exists() && film(1984).exists());
        assert_eq!(fs::read_to_string(film(2021)).unwrap(), "Dune 01.mkv");
    }

    /// Une AppImage propose d'installer son lanceur et son icône.
    fn join_the_menu(runtime: &tokio::runtime::Runtime, dir: &Path, settings: &Arc<Memory>) {
        let mut s = Session::open(runtime, dir, settings);
        s.navigate("nav-settings");
        let shown = s.update(|window, _| window.try_find("menu-add").is_some());
        assert!(!shown, "nothing to offer outside an AppImage");

        let mut s = Session::open_sized(runtime, dir, settings, 1360., MenuState::Outdated);
        s.navigate("nav-settings");
        s.click_in(SETTINGS, "menu-update");
        s.settle(100);
        s.click_in(SETTINGS, "menu-remove");
        s.settle(100);
        s.capture("menu");
        s.click_in(SETTINGS, "menu-add");
        s.settle(100);
        s.capture("menu-ajoute");
    }

    /// Par défaut, seules les vidéos du dossier lui-même sont listées.
    fn include_subfolders(runtime: &tokio::runtime::Runtime, dir: &Path) {
        let root = dir.join("profond");
        fs::create_dir_all(root.join("Dark/vide")).unwrap();
        for name in ["Dune.2021.mkv", "Dark/dark.s01e01.mkv"] {
            fs::write(root.join(name), name).unwrap();
        }
        let settings = Arc::new(Memory(Mutex::new(Settings {
            ui_language: Some("fr".into()),
            theme: ThemeChoice::Light,
            ..Settings::default()
        })));
        // Largeur minimale de la fenêtre.
        let mut s = Session::open_sized(runtime, dir, &settings, 900., MenuState::Unavailable);
        let open = |s: &mut Session, folder: PathBuf| {
            let app = s.app.clone();
            s.update(|window, cx| app.update(cx, |app, cx| app.open_folder(folder, window, cx)));
            s.settle(400);
        };
        open(&mut s, root.clone());
        assert!(s.shows_row(0) && !s.shows_row(1), "only the direct video");
        s.click("subfolders");
        s.settle(400);
        assert!(s.shows_row(1) && !s.shows_row(2), "both videos");
        assert!(settings.load().unwrap().subfolders);
        let right = |s: &mut Session, id: &'static str| {
            s.update(|window, _| window.find(id).bounds().right())
        };
        let (rename, option) = (right(&mut s, "rename"), right(&mut s, "subfolders"));
        assert!(
            rename <= option + px(1.),
            "the button stays beside the panel"
        );
        s.capture("sous-dossiers");
        s.click("subfolders");
        s.settle(400);
        assert!(!s.shows_row(1));
        fs::remove_file(root.join("Dune.2021.mkv")).unwrap();
        open(&mut s, root);
        s.capture("aucune-video-directe");
    }

    fn element(id: &[u8], data: &[u8]) -> Vec<u8> {
        let size = (data.len() as u64) | 1 << 56;
        [id, &size.to_be_bytes(), data].concat()
    }

    /// Petit fichier Matroska : une image et les pistes `(type, langue, titre)`.
    fn video(tracks: &[(u8, &str, &str)]) -> Vec<u8> {
        let all = [&[(1, "und", "")], tracks].concat();
        let (mut entries, mut blocks) = (Vec::new(), element(&[0xE7], &[0]));
        for (&(kind, language, title), number) in all.iter().zip(1_u8..) {
            let codec: &[u8] = match kind {
                1 => b"V_AV1",
                2 => b"A_EAC3",
                _ => b"S_TEXT/UTF8",
            };
            let fields = [
                element(&[0xD7], &[number]),
                element(&[0x73, 0xC5], &[number]),
                element(&[0x83], &[kind]),
                element(&[0x86], codec),
                element(&[0x22, 0xB5, 0x9C], language.as_bytes()),
                element(&[0x53, 0x6E], title.as_bytes()),
                element(&[0x88], &[u8::from(number <= 2)]),
            ];
            entries.extend(element(&[0xAE], &fields.concat()));
            let block = [&[0x80 | number, 0, 0, 0x80], language.as_bytes()].concat();
            blocks.extend(element(&[0xA3], &block));
        }
        let segment = [
            element(&[0x15, 0x49, 0xA9, 0x66], &[]),
            element(&[0x16, 0x54, 0xAE, 0x6B], &entries),
            element(&[0x1F, 0x43, 0xB6, 0x75], &blocks),
        ];
        [
            element(&[0x1A, 0x45, 0xDF, 0xA3], &[]),
            element(&[0x18, 0x53, 0x80, 0x67], &segment.concat()),
        ]
        .concat()
    }

    /// Langues des pistes d'une vidéo, `*` pour celles lancées par défaut.
    fn languages(path: &Path) -> String {
        let tracks = Matroska.read(path).unwrap().unwrap().tracks;
        let shown = tracks
            .iter()
            .map(|t| format!("{}{}", t.language.code(), if t.default { "*" } else { "" }));
        shown.collect::<Vec<_>>().join(" ")
    }

    /// Réglages par langue, exception sur un épisode, arrêt, puis réécriture.
    fn choose_tracks(runtime: &tokio::runtime::Runtime, dir: &Path) {
        let root = dir.join("pistes");
        fs::create_dir_all(&root).unwrap();
        let full = [
            (2, "jpn", "VO"),
            (2, "fre", "VFF"),
            (2, "eng", ""),
            (17, "fre", "Forcés"),
            (17, "fre", "Complets"),
            (17, "eng", "SDH"),
        ];
        let named = "Séries/Dark/Saison 01/Dark - S01-E03 - Titre de l'épisode 3.mkv";
        fs::create_dir_all(root.join(named).parent().unwrap()).unwrap();
        for (name, content) in [
            ("dark.s01e01.mkv", video(&full)),
            ("dark.s01e02.mkv", video(&full)),
            (named, video(&full)),
            ("dark.s01e04.mkv", video(&full[..1])),
            ("The.Matrix.1999.avi", b"RIFF....AVI ".to_vec()),
        ] {
            fs::write(root.join(name), content).unwrap();
        }
        let settings = Arc::new(Memory(Mutex::new(Settings {
            ui_language: Some("fr".into()),
            subfolders: true,
            theme: ThemeChoice::Light,
            ..Settings::default()
        })));
        let mut s = Session::open(runtime, dir, &settings);
        let (app, folder) = (s.app.clone(), root.clone());
        s.update(|window, cx| app.update(cx, |app, cx| app.open_folder(folder, window, cx)));
        s.settle(500);
        s.wait_enabled("rename");
        s.select(0);
        s.open_tab(1);
        s.capture("pistes-serie");

        s.navigate("nav-settings");
        for id in [
            "keep-series-audio-ja",
            "keep-series-audio-fr",
            "launch-series-audio-ja",
            "keep-series-subtitle-fr",
            "launch-series-subtitle-fr",
        ] {
            s.click_in(SETTINGS, id);
            s.settle(50);
        }
        s.capture("reglages-pistes");
        let rules = settings.load().unwrap().series_tracks;
        assert_eq!(rules.default_audio, Some(Language::new("ja")));
        assert_eq!(rules.default_subtitles, Some(Language::new("fr")));
        assert_eq!((rules.audio.len(), rules.subtitles.len()), (2, 1));

        // Seul le deuxième épisode perd sa VO et garde l'anglais.
        s.navigate("nav-all");
        s.select(0);
        s.capture("pistes-reglees");
        let second = (1..=4)
            .find(|&row| {
                s.select(row);
                let app = s.app.clone();
                s.update(|_, cx| app.read(cx).current_file(cx))
                    == Some(root.join("dark.s01e02.mkv"))
            })
            .unwrap();
        s.select(second);
        s.click_in(DETAIL, "whole-series");
        s.click_in(DETAIL, "keep-tracks-audio-0");
        s.click_in(DETAIL, "keep-tracks-audio-2");
        s.click_in(DETAIL, "launch-tracks-audio-1");
        s.capture("pistes-exception");

        // Arrêter ne change rien, même pendant la première vidéo.
        s.writer.hold.store(true, Ordering::Relaxed);
        s.click("rename");
        s.settle(500);
        s.capture("pistes-confirmation");
        s.click("ok");
        s.settle(400);
        s.capture("pistes-progression");
        s.click("stop");
        s.wait_enabled("rename");
        assert_eq!(
            languages(&root.join("dark.s01e01.mkv"))
                .matches(' ')
                .count(),
            5
        );
        assert!(!dir.join("corbeille").exists());
        s.capture("pistes-arret");

        s.writer.hold.store(false, Ordering::Relaxed);
        s.click("rename");
        s.settle(500);
        s.click("ok");
        let episode = |n: u32| {
            root.join(format!(
                "Séries/Dark/Saison 01/Dark - S01-E{n:02} - Titre de l'épisode {n}.mkv"
            ))
        };
        s.wait("tracks", || episode(4).exists() && episode(1).exists());
        assert_eq!(languages(&episode(1)), "ja* fr fr fr*");
        assert_eq!(languages(&episode(2)), "fr* en fr* fr");
        assert_eq!(
            languages(&episode(3)),
            "ja* fr fr fr*",
            "already well named"
        );
        assert_eq!(languages(&episode(4)), "ja*", "a single track stays");
        assert!(root.join("Films/Matrix (1999).avi").exists());
        let bin = dir.join("corbeille");
        assert!(!bin.exists() && !root.join("dark.s01e01.mkv").exists());
        assert_eq!(
            fs::read_dir(episode(1).parent().unwrap()).unwrap().count(),
            4
        );
        let idle = s.update(|window, _| window.find("rename").disabled());
        assert_eq!(
            idle,
            Some(true),
            "nothing more to do, the exception is kept"
        );
        s.capture("pistes-fini");

        // Un épisode de plus, avec la corbeille cette fois.
        s.navigate("nav-settings");
        s.click_in(SETTINGS, "originals-trash");
        s.settle(100);
        s.capture("reglages-originaux");
        assert_eq!(settings.load().unwrap().originals, Originals::Trash);
        fs::write(root.join("dark.s01e05.mkv"), video(&full)).unwrap();
        s.navigate("nav-all");
        let (app, folder) = (s.app.clone(), root.clone());
        s.update(|window, cx| app.update(cx, |app, cx| app.open_folder(folder, window, cx)));
        s.settle(500);
        s.wait_enabled("rename");
        s.click("rename");
        s.settle(500);
        s.capture("corbeille-confirmation");
        s.click("ok");
        s.wait("trash", || episode(5).exists());
        assert_eq!(fs::read(bin.join("dark.s01e05.mkv")).unwrap(), video(&full));
    }

    /// Un dossier de 10 000 vidéos doit rester fluide.
    fn measure_large_folder(s: &mut Session, dir: &Path) {
        let root = dir.join("large");
        fs::create_dir_all(&root).unwrap();
        let content = video(&[
            (2, "jpn", "VO"),
            (2, "fre", "VF"),
            (17, "fre", "Forcés"),
            (17, "fre", "Complets"),
            (17, "eng", ""),
        ]);
        for n in 0..10_000 {
            fs::write(
                root.join(format!("Dark.S01E{:02}.v{n}.mkv", n % 10 + 1)),
                &content,
            )
            .unwrap();
        }
        let app = s.app.clone();
        let start = Instant::now();
        s.update(|window, cx| app.update(cx, |app, cx| app.open_folder(root, window, cx)));
        let limit = Instant::now() + Duration::from_secs(60);
        let mut slowest = Duration::ZERO;
        loop {
            let frame = Instant::now();
            let done = s.update(|window, _| window.try_find(("file", 5_usize)).is_some());
            let idle = done && s.update(|window, _| window.try_find("identify-progress").is_none());
            slowest = slowest.max(frame.elapsed());
            if idle {
                break;
            }
            assert!(Instant::now() < limit, "timeout: large folder");
            s.settle(20);
        }
        let total = start.elapsed();
        let start = Instant::now();
        for _ in 0..20 {
            s.update(|_, _| {});
        }
        let frame = start.elapsed() / 20;
        println!("10 000 files: ready in {total:?}, slowest step {slowest:?}, frame {frame:?}");
    }
}
