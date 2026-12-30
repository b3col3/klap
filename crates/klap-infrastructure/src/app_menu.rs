use std::{
    env, fs, io,
    path::{Path, PathBuf},
};

use directories::BaseDirs;
use klap_application::{AppMenu, MenuState, PortError};

const ICON: &[u8] = include_bytes!("../../../packaging/icon-256.png");
/// Distingue notre lanceur de celui qu'une autre source aurait installé.
const MARK: &str = "X-Klap-AppImage=true";

/// Lanceur freedesktop d'une AppImage, installé pour l'utilisateur courant.
///
/// Sous Wayland, c'est lui qui donne son icône à la fenêtre.
#[derive(Debug, Default)]
pub struct DesktopMenu(Option<Target>);

#[derive(Debug)]
struct Target {
    appimage: PathBuf,
    entry: PathBuf,
    icon: PathBuf,
}

impl DesktopMenu {
    /// Sans effet hors d'une AppImage.
    pub fn locate() -> Self {
        let appimage = || {
            // Une AppImage transmet ces variables aux programmes qu'elle lance :
            // il faut vérifier que c'est bien la nôtre.
            let mounted = PathBuf::from(env::var_os("APPDIR")?).canonicalize().ok()?;
            let program = env::current_exe().ok()?.canonicalize().ok()?;
            program.starts_with(mounted).then_some(())?;
            env::var_os("APPIMAGE").map(PathBuf::from)
        };
        match (appimage(), BaseDirs::new()) {
            (Some(appimage), Some(dirs)) => Self::new(appimage, dirs.data_dir()),
            _ => Self::default(),
        }
    }

    fn new(appimage: PathBuf, data: &Path) -> Self {
        Self(Some(Target {
            appimage,
            entry: data.join("applications/klap.desktop"),
            icon: data.join("icons/hicolor/256x256/apps/klap.png"),
        }))
    }

    /// Emplacements, sauf si le lanceur en place n'est pas le nôtre.
    fn writable(&self) -> Result<&Target, PortError> {
        match (&self.0, self.state()) {
            (Some(target), state) if state != MenuState::Foreign => Ok(target),
            _ => Err(PortError::new("klap.desktop was not created by Klap")),
        }
    }
}

impl AppMenu for DesktopMenu {
    fn state(&self) -> MenuState {
        let Some(target) = &self.0 else {
            return MenuState::Unavailable;
        };
        let current = match fs::read(&target.entry) {
            Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
            Err(error) if error.kind() == io::ErrorKind::NotFound => return MenuState::Absent,
            Err(_) => return MenuState::Foreign,
        };
        if !current.lines().any(|line| line == MARK) {
            return MenuState::Foreign;
        }
        let same = target.launcher().is_ok_and(|expected| expected == current)
            && fs::read(&target.icon).is_ok_and(|icon| icon == ICON);
        if same {
            MenuState::Installed
        } else {
            MenuState::Outdated
        }
    }

    fn install(&self) -> Result<(), PortError> {
        let target = self.writable()?;
        let launcher = target.launcher()?;
        let had_icon = target.icon.exists();
        write(&target.icon, ICON)?;
        write(&target.entry, launcher.as_bytes()).inspect_err(|_| {
            if !had_icon {
                let _ = fs::remove_file(&target.icon);
            }
        })
    }

    fn remove(&self) -> Result<(), PortError> {
        let target = self.writable()?;
        for path in [&target.entry, &target.icon] {
            match fs::remove_file(path) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => {
                    return Err(PortError::new(error));
                }
                _ => {}
            }
        }
        Ok(())
    }
}

impl Target {
    fn launcher(&self) -> Result<String, PortError> {
        let program = plain(&self.appimage)?;
        let mut exec = String::new();
        for c in program.chars() {
            match c {
                // Une fois pour les guillemets, une fois pour le fichier.
                '\\' => exec.push_str(r"\\\\"),
                '"' | '`' | '$' => exec.extend(['\\', '\\', c]),
                '%' => exec.push_str("%%"),
                _ => exec.push(c),
            }
        }
        let icon = plain(&self.icon)?.replace('\\', r"\\");
        Ok(format!(
            "[Desktop Entry]\n\
             Type=Application\n\
             Name=Klap\n\
             Comment=Rename and organize movies, series and anime\n\
             Comment[fr]=Renomme et range films, séries et animes\n\
             Exec=\"{exec}\"\n\
             Icon={icon}\n\
             Terminal=false\n\
             Categories=AudioVideo;Video;\n\
             StartupWMClass=klap\n\
             {MARK}\n"
        ))
    }
}

/// Un chemin qui tient sur une ligne du lanceur.
fn plain(path: &Path) -> Result<&str, PortError> {
    path.to_str()
        .filter(|p| !p.contains(char::is_control))
        .ok_or_else(|| PortError::new(format!("unsupported path: {}", path.display())))
}

/// Écrit à côté puis renomme : jamais de fichier à moitié écrit.
fn write(path: &Path, content: &[u8]) -> Result<(), PortError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(PortError::new)?;
    }
    let partial = path.with_extension("klap-partial");
    fs::write(&partial, content)
        .and_then(|()| fs::rename(&partial, path))
        .map_err(|error| {
            let _ = fs::remove_file(&partial);
            PortError::new(error)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files(root: &Path) -> usize {
        walkdir::WalkDir::new(root)
            .into_iter()
            .filter(|e| e.as_ref().unwrap().file_type().is_file())
            .count()
    }

    #[test]
    fn installs_updates_and_removes() {
        let dir = tempfile::tempdir().unwrap();
        let menu = DesktopMenu::new("/opt/klap.AppImage".into(), dir.path());
        assert_eq!(menu.state(), MenuState::Absent);
        menu.install().unwrap();
        assert_eq!(menu.state(), MenuState::Installed);
        assert_eq!(files(dir.path()), 2);

        let moved = DesktopMenu::new("/home/a/klap.AppImage".into(), dir.path());
        assert_eq!(moved.state(), MenuState::Outdated);
        moved.install().unwrap();
        assert_eq!(moved.state(), MenuState::Installed);

        moved.remove().unwrap();
        assert_eq!(moved.state(), MenuState::Absent);
        assert_eq!(files(dir.path()), 0);
        assert_eq!(DesktopMenu::default().state(), MenuState::Unavailable);
        assert!(DesktopMenu::default().install().is_err());
    }

    #[test]
    fn escapes_the_program_path() {
        let dir = tempfile::tempdir().unwrap();
        let path = r#"/a b/100% "x" $y `z` \é.AppImage"#;
        let menu = DesktopMenu::new(path.into(), dir.path());
        let launcher = menu.0.as_ref().unwrap().launcher().unwrap();
        let expected = r#"Exec="/a b/100%% \\"x\\" \\$y \\`z\\` \\\\é.AppImage""#;
        assert!(launcher.lines().any(|l| l == expected), "{launcher}");

        let menu = DesktopMenu::new("/a\nExec=b".into(), dir.path());
        assert!(menu.install().is_err());
        assert_eq!(files(dir.path()), 0);
    }

    #[test]
    fn leaves_foreign_launchers_alone() {
        let dir = tempfile::tempdir().unwrap();
        let entry = dir.path().join("applications/klap.desktop");
        fs::create_dir_all(entry.parent().unwrap()).unwrap();
        fs::write(&entry, "[Desktop Entry]\nName=Autre\n").unwrap();
        let menu = DesktopMenu::new("/opt/klap.AppImage".into(), dir.path());
        assert_eq!(menu.state(), MenuState::Foreign);
        assert!(menu.install().is_err() && menu.remove().is_err());
        assert_eq!(files(dir.path()), 1);
        assert!(fs::read_to_string(&entry).unwrap().contains("Autre"));
    }

    #[test]
    fn a_failure_leaves_nothing_behind() {
        let dir = tempfile::tempdir().unwrap();
        // Un fichier prend la place du dossier des lanceurs.
        fs::write(dir.path().join("applications"), "").unwrap();
        let target = DesktopMenu::new("/opt/klap.AppImage".into(), dir.path());
        assert!(target.install().is_err());
        assert_eq!(files(dir.path()), 1);
    }
}
