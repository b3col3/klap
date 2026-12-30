use std::{
    fs::{self, File, FileTimes, OpenOptions},
    io,
    path::{Path, PathBuf},
};

use klap_application::{FileMover, PortError};

#[derive(Debug, Default)]
pub struct DiskMover;

impl FileMover for DiskMover {
    fn is_occupied(&self, destination: &Path, source: &Path) -> bool {
        self.exists(destination) && !is_same_file(destination, source)
    }

    fn exists(&self, path: &Path) -> bool {
        // Sans suivre les liens : un lien cassé occupe aussi la place.
        fs::symlink_metadata(path).is_ok()
    }

    fn rename(&self, from: &Path, to: &Path) -> Result<(), PortError> {
        match rename_exclusive(from, to) {
            Err(e) if e.kind() == io::ErrorKind::CrossesDevices => copy_then_remove(from, to),
            result => result,
        }
        .map_err(PortError::new)
    }

    fn create_dirs(&self, path: &Path) -> Result<Vec<PathBuf>, PortError> {
        let mut missing: Vec<PathBuf> = path
            .ancestors()
            .take_while(|p| !p.as_os_str().is_empty() && !p.exists())
            .map(Path::to_path_buf)
            .collect();
        missing.reverse();
        fs::create_dir_all(path).map_err(PortError::new)?;
        Ok(missing)
    }

    fn remove_dir_if_empty(&self, path: &Path) {
        // `remove_dir` refuse de lui-même un dossier non vide.
        let _ = fs::remove_dir(path);
    }
}

/// Vrai si les deux chemins mènent au même fichier, par exemple `film.mkv` et
/// `Film.mkv` sur un disque insensible à la casse.
fn is_same_file(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    let same_but_case = a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase();
    // Deux liens physiques vers les mêmes données restent deux fichiers.
    same_but_case && matches!((fs::canonicalize(a), fs::canonicalize(b)), (Ok(a), Ok(b)) if a == b)
}

/// Renomme sans jamais écraser, même si la destination apparaît entre-temps.
#[cfg(unix)]
fn rename_exclusive(from: &Path, to: &Path) -> io::Result<()> {
    use rustix::{
        fs::{CWD, RenameFlags, renameat_with},
        io::Errno,
    };
    match renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE) {
        // Certains systèmes de fichiers (réseau, FUSE) ignorent cette option.
        Err(Errno::INVAL | Errno::NOSYS | Errno::NOTSUP) => checked_rename(from, to),
        result => result.map_err(Into::into),
    }
}

#[cfg(not(unix))]
fn rename_exclusive(from: &Path, to: &Path) -> io::Result<()> {
    checked_rename(from, to)
}

fn checked_rename(from: &Path, to: &Path) -> io::Result<()> {
    if fs::symlink_metadata(to).is_ok() {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    fs::rename(from, to)
}

/// Déplacement entre deux disques. La source n'est supprimée qu'une fois la
/// copie écrite, contrôlée et mise en place.
fn copy_then_remove(from: &Path, to: &Path) -> io::Result<()> {
    if fs::symlink_metadata(to).is_ok() {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    let mut partial = to.as_os_str().to_owned();
    partial.push(".klap-part");
    let partial = PathBuf::from(partial);

    let result = copy_checked(from, &partial).and_then(|()| rename_exclusive(&partial, to));
    if let Err(error) = result {
        if error.kind() != io::ErrorKind::AlreadyExists {
            let _ = fs::remove_file(&partial);
        }
        return Err(error);
    }
    fs::remove_file(from)
}

fn copy_checked(from: &Path, partial: &Path) -> io::Result<()> {
    let mut source = File::open(from)?;
    let metadata = source.metadata()?;
    let mut target = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(partial)?;
    let copied = io::copy(&mut source, &mut target)?;
    let mut times = FileTimes::new();
    if let Ok(modified) = metadata.modified() {
        times = times.set_modified(modified);
    }
    target.set_times(times)?;
    target.sync_all()?;
    if copied != metadata.len() || fs::metadata(partial)?.len() != metadata.len() {
        return Err(io::Error::other("incomplete copy"));
    }
    // Des droits non transférables (FAT, partage réseau) ne bloquent pas.
    let _ = fs::set_permissions(partial, metadata.permissions());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn never_overwrites() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (dir.path().join("a"), dir.path().join("b"));
        fs::write(&a, "a").unwrap();
        fs::write(&b, "b").unwrap();
        assert!(DiskMover.rename(&a, &b).is_err());
        assert!(checked_rename(&a, &b).is_err());
        assert!(copy_then_remove(&a, &b).is_err());
        assert_eq!(fs::read_to_string(&a).unwrap(), "a");
        assert_eq!(fs::read_to_string(&b).unwrap(), "b");
    }

    #[test]
    fn copies_between_disks() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (dir.path().join("a"), dir.path().join("b"));
        fs::write(&a, "contenu").unwrap();
        let modified = fs::metadata(&a).unwrap().modified().unwrap();
        copy_then_remove(&a, &b).unwrap();
        assert!(!a.exists());
        assert_eq!(fs::read_to_string(&b).unwrap(), "contenu");
        assert_eq!(fs::metadata(&b).unwrap().modified().unwrap(), modified);
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn reports_created_directories_only() {
        let dir = tempfile::tempdir().unwrap();
        let deep = dir.path().join("x/y");
        assert_eq!(
            DiskMover.create_dirs(&deep).unwrap(),
            [dir.path().join("x"), deep.clone()]
        );
        assert!(DiskMover.create_dirs(&deep).unwrap().is_empty());
    }
}
