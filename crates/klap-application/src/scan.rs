use std::{path::Path, sync::Arc};

use klap_domain::{MediaFile, ParsedName};

use crate::{MediaScanner, NameParser, PortError};

#[derive(Debug, Clone)]
pub struct ScannedFile {
    pub file: MediaFile,
    pub parsed: ParsedName,
}

/// Liste les vidéos d'un dossier et analyse leur nom.
pub struct ScanLibrary {
    scanner: Arc<dyn MediaScanner>,
    parser: Arc<dyn NameParser>,
}

impl ScanLibrary {
    pub fn new(scanner: Arc<dyn MediaScanner>, parser: Arc<dyn NameParser>) -> Self {
        Self { scanner, parser }
    }

    pub fn run(&self, root: &Path, subfolders: bool) -> Result<Vec<ScannedFile>, PortError> {
        let files = self.scanner.scan(root, subfolders)?;
        Ok(files
            .into_iter()
            .map(|file| {
                let relative = file.path.strip_prefix(root).unwrap_or(&file.path);
                ScannedFile {
                    parsed: self.parser.parse(relative),
                    file,
                }
            })
            .collect())
    }
}
