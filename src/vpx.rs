//! Reading and writing the OLE compound file container of a .vpx table.
//!
//! Every stream is copied byte for byte, except the ones replaced or added by the caller.

use anyhow::{Context, Result};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

pub struct VpxFile {
    pub version: cfb::Version,
    /// Storages (without the root), parents before children
    pub storages: Vec<(PathBuf, [u8; 16])>,
    pub root_clsid: [u8; 16],
    /// Streams in file order, with their content
    pub streams: Vec<(PathBuf, Vec<u8>)>,
}

impl VpxFile {
    pub fn read(path: &Path) -> Result<Self> {
        let mut comp = cfb::open(path).with_context(|| tr!("'{}' is not a valid VPX file", "'{}' ist keine gültige VPX-Datei", "'{}' n'est pas un fichier VPX valide", path.display()))?;
        let version = comp.version();
        let root_clsid = *comp.root_entry().clsid().as_bytes();
        let mut storages = Vec::new();
        let mut stream_paths = Vec::new();
        for entry in comp.walk() {
            if entry.is_root() {
                continue;
            }
            if entry.is_storage() {
                storages.push((entry.path().to_path_buf(), *entry.clsid().as_bytes()));
            } else if entry.is_stream() {
                stream_paths.push(entry.path().to_path_buf());
            }
        }
        storages.sort_by_key(|(p, _)| p.components().count());
        let mut streams = Vec::with_capacity(stream_paths.len());
        for p in stream_paths {
            let mut data = Vec::new();
            comp.open_stream(&p)?.read_to_end(&mut data).with_context(|| tr!("stream {} not readable", "Stream {} nicht lesbar", "flux {} illisible", p.display()))?;
            streams.push((p, data));
        }
        Ok(Self { version, storages, root_clsid, streams })
    }

    pub fn stream(&self, path: &str) -> Option<&[u8]> {
        let wanted = Path::new(path);
        self.streams.iter().find(|(p, _)| p == wanted).map(|(_, d)| d.as_slice())
    }

    /// File format version of the table (`GameStg/Version`)
    pub fn file_version(&self) -> i32 {
        self.stream("/GameStg/Version")
            .filter(|d| d.len() >= 4)
            .map(|d| i32::from_le_bytes([d[0], d[1], d[2], d[3]]))
            .unwrap_or(0)
    }

    /// The container, with the streams in 'replacements' (by stream path) replaced and the streams
    /// in 'added' appended
    pub fn to_bytes(&self, replacements: &HashMap<PathBuf, Vec<u8>>, added: &[(PathBuf, Vec<u8>)]) -> Result<Vec<u8>> {
        // Built in memory (cfb needs Read + Write + Seek), then written in one go
        let total: usize = self.streams.iter().map(|(_, d)| d.len()).sum();
        let buffer = std::io::Cursor::new(Vec::with_capacity(total + total / 8));
        let mut comp = cfb::CompoundFile::create_with_version(self.version, buffer)?;
        if self.root_clsid != [0; 16] {
            comp.set_storage_clsid("/", uuid_from(self.root_clsid))?;
        }
        for (p, clsid) in &self.storages {
            comp.create_storage(p)?;
            if *clsid != [0; 16] {
                comp.set_storage_clsid(p, uuid_from(*clsid))?;
            }
        }
        let streams = self.streams.iter().map(|(p, d)| (p, replacements.get(p).unwrap_or(d))).chain(added.iter().map(|(p, d)| (p, d)));
        for (p, data) in streams {
            let mut stream = comp.create_stream(p)?;
            stream.write_all(data)?;
        }
        comp.flush()?;
        Ok(comp.into_inner().into_inner())
    }

    /// Writes the container to 'path' (see to_bytes)
    pub fn write(&self, path: &Path, replacements: &HashMap<PathBuf, Vec<u8>>, added: &[(PathBuf, Vec<u8>)]) -> Result<usize> {
        let bytes = self.to_bytes(replacements, added)?;
        std::fs::write(path, &bytes).with_context(|| tr!("'{}' cannot be written", "'{}' kann nicht geschrieben werden", "impossible d'écrire '{}'", path.display()))?;
        Ok(bytes.len())
    }
}

fn uuid_from(bytes: [u8; 16]) -> uuid::Uuid {
    uuid::Uuid::from_bytes(bytes)
}
