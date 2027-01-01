//! Pistes des fichiers Matroska et `WebM` (RFC 9559), sans outil externe.
//!
//! Retirer une piste ne touche pas au contenu des autres : leurs blocs sont
//! recopiés tels quels.

mod ebml;
mod read;
mod write;

use std::{fs, io, path::Path};

use klap_application::{PortError, TrackReader, TrackWriter, VideoContent};
use klap_domain::{TrackEdit, VideoTags};
use thiserror::Error;

mod id {
    pub const EBML: u32 = 0x1A45_DFA3;
    pub const SEGMENT: u32 = 0x1853_8067;
    pub const SEEK_HEAD: u32 = 0x114D_9B74;
    pub const SEEK: u32 = 0x4DBB;
    pub const SEEK_ID: u32 = 0x53AB;
    pub const SEEK_POSITION: u32 = 0x53AC;
    pub const VOID: u32 = 0xEC;
    pub const CRC: u32 = 0xBF;
    pub const INFO: u32 = 0x1549_A966;
    pub const TRACKS: u32 = 0x1654_AE6B;
    pub const CHAPTERS: u32 = 0x1043_A770;
    pub const ATTACHMENTS: u32 = 0x1941_A469;

    pub const TRACK: u32 = 0xAE;
    pub const TRACK_NUMBER: u32 = 0xD7;
    pub const TRACK_UID: u32 = 0x73C5;
    pub const TRACK_TYPE: u32 = 0x83;
    pub const FLAG_DEFAULT: u32 = 0x88;
    pub const FLAG_FORCED: u32 = 0x55AA;
    pub const FLAG_HEARING: u32 = 0x55AB;
    pub const FLAG_VISUAL: u32 = 0x55AC;
    pub const FLAG_COMMENTARY: u32 = 0x55AF;
    pub const NAME: u32 = 0x536E;
    pub const LANGUAGE: u32 = 0x22_B59C;
    pub const LANGUAGE_BCP47: u32 = 0x22_B59D;
    pub const CODEC: u32 = 0x86;
    pub const AUDIO: u32 = 0xE1;
    pub const CHANNELS: u32 = 0x9F;
    pub const TRACK_OPERATION: u32 = 0xE2;
    pub const TRACK_OVERLAY: u32 = 0x6FAB;

    pub const CLUSTER: u32 = 0x1F43_B675;
    pub const TIMESTAMP: u32 = 0xE7;
    pub const SILENT_TRACKS: u32 = 0x5854;
    pub const POSITION: u32 = 0xA7;
    pub const PREVIOUS_SIZE: u32 = 0xAB;
    pub const SIMPLE_BLOCK: u32 = 0xA3;
    pub const BLOCK_GROUP: u32 = 0xA0;
    pub const BLOCK: u32 = 0xA1;
    pub const ENCRYPTED_BLOCK: u32 = 0xAF;

    pub const CUES: u32 = 0x1C53_BB6B;
    pub const CUE_POINT: u32 = 0xBB;
    pub const CUE_TIME: u32 = 0xB3;
    pub const CUE_TRACK_POSITIONS: u32 = 0xB7;
    pub const CUE_TRACK: u32 = 0xF7;
    pub const CUE_CLUSTER_POSITION: u32 = 0xF1;
    pub const CUE_RELATIVE_POSITION: u32 = 0xF0;
    pub const CUE_DURATION: u32 = 0xB2;

    pub const TAGS: u32 = 0x1254_C367;
    pub const TAG: u32 = 0x7373;
    pub const TARGETS: u32 = 0x63C0;
    pub const TAG_LEVEL: u32 = 0x68CA;
    pub const TAG_TRACK_UID: u32 = 0x63C5;
    pub const TAG_EDITION_UID: u32 = 0x63C9;
    pub const TAG_CHAPTER_UID: u32 = 0x63C4;
    pub const TAG_ATTACHMENT_UID: u32 = 0x63C6;
    pub const SIMPLE_TAG: u32 = 0x67C8;
    pub const TAG_NAME: u32 = 0x45A3;
    pub const TAG_STRING: u32 = 0x4487;
    pub const TITLE: u32 = 0x7BA9;
}

/// Un en-tête plus gros est anormal ; on évite de saturer la mémoire.
const MAX_IN_MEMORY: u64 = 256 << 20;

#[derive(Debug, Error)]
pub enum Problem {
    #[error("{0}")]
    Io(#[from] io::Error),
    #[error("the video is damaged or incomplete")]
    Damaged,
    #[error("the video was recorded as a live stream and has no index")]
    UnknownSize,
    #[error("the video uses an unsupported structure ({0})")]
    Unsupported(&'static str),
    #[error("the file changed while it was being processed")]
    Changed,
    #[error("the copy does not match the original")]
    Mismatch,
    #[error("stopped")]
    Stopped,
}

#[derive(Debug, Default)]
pub struct Matroska;

impl TrackReader for Matroska {
    fn read(&self, video: &Path) -> Result<Option<VideoContent>, PortError> {
        read::content(video).map_err(PortError::new)
    }
}

impl TrackWriter for Matroska {
    fn write(
        &self,
        source: &Path,
        output: &Path,
        edit: &TrackEdit,
        tags: Option<&VideoTags>,
        progress: &dyn Fn(f32) -> bool,
    ) -> Result<(), PortError> {
        write::copy(source, output, edit, tags, progress).map_err(|problem| {
            let _ = fs::remove_file(output);
            PortError::new(problem)
        })
    }

    fn discard(&self, output: &Path) {
        if let Err(error) = fs::remove_file(output) {
            tracing::warn!(%error, file = %output.display(), "copy not removed");
        }
    }
}

#[cfg(test)]
mod tests;
