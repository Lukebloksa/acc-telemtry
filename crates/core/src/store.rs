use std::{
    cmp::Reverse,
    collections::BTreeMap,
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

use flate2::{Compression, read::GzDecoder, write::GzEncoder};
use serde::{Deserialize, Serialize};

use crate::lap::{Lap, LapInfo};

const EXTENSION: &str = "acclap";
const MAGIC: &[u8; 8] = b"ACCLAP01";
const MAX_HEADER_BYTES: u32 = 1 << 20;
const MAX_SAMPLES: usize = 1 << 20;

/// Složka s koly. Každé kolo je jeden soubor: značka, délka hlavičky, hlavička v JSON
/// a za ní zabalené sloupce čísel `f32`. Hlavička jde přečíst bez rozbalování dat.
#[derive(Clone, Debug)]
pub struct LapStore {
    folder: PathBuf,
}

#[derive(Serialize, Deserialize)]
struct Header {
    info: LapInfo,
    samples: usize,
    channels: Vec<String>,
}

#[derive(Debug, Default)]
pub struct LapList {
    /// Od nejnovějšího.
    pub laps: Vec<LapInfo>,
    /// Kolik souborů se nepodařilo přečíst.
    pub damaged: usize,
}

impl LapStore {
    pub fn new(folder: impl Into<PathBuf>) -> Self {
        Self { folder: folder.into() }
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    pub fn save(&self, lap: &Lap) -> io::Result<()> {
        fs::create_dir_all(&self.folder)?;
        let path = self.path(&lap.info.id);
        let temporary = path.with_extension("tmp");

        let header = serde_json::to_vec(&Header {
            info: lap.info.clone(),
            samples: lap.channels.values().next().map_or(0, Vec::len),
            channels: lap.channels.keys().cloned().collect(),
        })?;

        // Nejdřív vedle a pak přejmenovat, ať po výpadku nezůstane půlka kola.
        let mut file = File::create(&temporary)?;
        file.write_all(MAGIC)?;
        file.write_all(&(header.len() as u32).to_le_bytes())?;
        file.write_all(&header)?;
        let mut gzip = GzEncoder::new(file, Compression::fast());
        for values in lap.channels.values() {
            let bytes: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
            gzip.write_all(&bytes)?;
        }
        gzip.finish()?.sync_all()?;
        fs::rename(&temporary, &path)
    }

    pub fn load(&self, id: &str) -> io::Result<Lap> {
        let mut file = File::open(self.path(id))?;
        let header = read_header(&mut file)?;
        let mut gzip = GzDecoder::new(file);
        let mut bytes = vec![0; header.samples * size_of::<f32>()];
        let mut channels = BTreeMap::new();
        for name in header.channels {
            gzip.read_exact(&mut bytes)?;
            let values = bytes.as_chunks().0.iter().map(|b| f32::from_le_bytes(*b)).collect();
            channels.insert(name, values);
        }
        Ok(Lap { info: header.info, channels })
    }

    /// Seznam uložených kol. Poškozený soubor přeskočí, jen ho započítá.
    pub fn list(&self) -> io::Result<LapList> {
        let mut list = LapList::default();
        for path in self.files()? {
            match File::open(&path).and_then(|mut file| read_header(&mut file)) {
                Ok(header) => list.laps.push(header.info),
                Err(_) => list.damaged += 1,
            }
        }
        list.laps.sort_by_key(|lap| Reverse((lap.recorded_at, lap.lap_number)));
        Ok(list)
    }

    /// Smaže všechna kola ve složce.
    pub fn clear(&self) -> io::Result<()> {
        self.files()?.into_iter().try_for_each(fs::remove_file)
    }

    fn files(&self) -> io::Result<Vec<PathBuf>> {
        let entries = match fs::read_dir(&self.folder) {
            Ok(entries) => entries,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e),
        };
        let paths = entries.map(|entry| Ok(entry?.path())).collect::<io::Result<Vec<_>>>()?;
        Ok(paths.into_iter().filter(|p| p.extension().is_some_and(|e| e == EXTENSION)).collect())
    }

    fn path(&self, id: &str) -> PathBuf {
        self.folder.join(format!("{id}.{EXTENSION}"))
    }
}

fn read_header(file: &mut impl Read) -> io::Result<Header> {
    let invalid = || io::Error::new(io::ErrorKind::InvalidData, "damaged lap file");
    let mut magic = [0; 8];
    file.read_exact(&mut magic)?;
    let mut length = [0; 4];
    file.read_exact(&mut length)?;
    let length = u32::from_le_bytes(length);
    if &magic != MAGIC || length > MAX_HEADER_BYTES {
        return Err(invalid());
    }
    let mut bytes = vec![0; length as usize];
    file.read_exact(&mut bytes)?;
    let header: Header = serde_json::from_slice(&bytes)?;
    if header.samples > MAX_SAMPLES { Err(invalid()) } else { Ok(header) }
}
