//! The blobs of a pbf file. `osm_pbf_iter::BlobReader` takes whatever it cannot read as the
//! end of the file; here it is an error, so that a broken file is not taken for an empty one.
use std::io::{self, Read};

use libdeflater::Decompressor;
use protobuf_iter::MessageIter;

use super::osm::invalid;
use super::ReadFull;

/// longest header of a blob, by the pbf specification
const MAX_HEADER_SIZE: u32 = 64 * 1024;

/// The data of an `OSMData` blob, as it is in the file
pub(super) enum Blob {
    Raw(Vec<u8>),
    Zlib { data: Vec<u8>, raw_size: u32 },
}

impl Blob {
    fn parse(blob: &[u8]) -> io::Result<Self> {
        let mut raw_size = 0;
        let mut zlib = None;
        for field in MessageIter::new(blob) {
            let compression = match field.tag {
                1 => return Ok(Blob::Raw(field.value.get_data().to_vec())),
                2 => {
                    raw_size = field.value.into();
                    continue;
                }
                3 => {
                    zlib = Some(field.value.get_data().to_vec());
                    continue;
                }
                4 => "lzma",
                5 => "bzip2",
                6 => "lz4",
                7 => "zstd",
                _ => continue,
            };
            return Err(invalid(format!(
                "pbf compressed with {compression}: only zlib is supported"
            )));
        }
        zlib.map(|data| Blob::Zlib { data, raw_size })
            .ok_or_else(|| invalid("broken pbf: a blob has no data".to_string()))
    }

    pub(super) fn into_data(self) -> io::Result<Vec<u8>> {
        match self {
            Blob::Raw(data) => Ok(data),
            Blob::Zlib { data, raw_size } => {
                let mut raw = vec![0; raw_size as usize];
                let len = Decompressor::new()
                    .zlib_decompress(&data, &mut raw)
                    .map_err(|e| invalid(format!("broken pbf: bad zlib data: {e}")))?;
                raw.truncate(len);
                Ok(raw)
            }
        }
    }
}

/// Iterates over the `OSMData` blobs of a pbf file. The ones of other types are skipped
pub(super) struct Blobs<R> {
    read: ReadFull<R>,
    /// whether no blob, of any type, was read yet
    empty: bool,
}

impl<R: Read> Blobs<R> {
    pub(super) fn new(read: R) -> Self {
        Blobs {
            read: ReadFull(read),
            empty: true,
        }
    }

    fn read_exact(&mut self, len: u32) -> io::Result<Vec<u8>> {
        let mut data = Vec::new();
        (&mut self.read).take(len.into()).read_to_end(&mut data)?;
        if data.len() < len as usize {
            return Err(truncated());
        }
        Ok(data)
    }

    /// the next `OSMData` blob, or `None` at the end of the file
    fn read_blob(&mut self) -> io::Result<Option<Blob>> {
        loop {
            let mut len = [0; 4];
            match self.read.read(&mut len)? {
                4 => {}
                0 if !self.empty => return Ok(None),
                0 => return Err(invalid("the file is empty".to_string())),
                _ => return Err(truncated()),
            }
            let len = u32::from_be_bytes(len);
            if len > MAX_HEADER_SIZE {
                return Err(not_pbf());
            }
            let header = self.read_exact(len)?;
            let mut is_data = None;
            let mut size = None;
            for field in MessageIter::new(&header) {
                match field.tag {
                    1 => is_data = Some(field.value.get_data() == b"OSMData"),
                    3 => size = Some(field.value.into()),
                    _ => {}
                }
            }
            let (Some(is_data), Some(size)) = (is_data, size) else {
                return Err(not_pbf());
            };
            let blob = self.read_exact(size)?;
            self.empty = false;
            if is_data {
                return Blob::parse(&blob).map(Some);
            }
        }
    }
}

impl<R: Read> Iterator for Blobs<R> {
    type Item = io::Result<Blob>;

    fn next(&mut self) -> Option<Self::Item> {
        self.read_blob().transpose()
    }
}

fn truncated() -> io::Error {
    invalid("broken pbf: the file ends in the middle of a blob".to_string())
}

fn not_pbf() -> io::Error {
    invalid("not an OSM PBF, OSM JSON or OSM XML file".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// returns at most one byte per `read`, like a `BufReader` at its buffer's edge
    struct OneByte<R>(R);

    impl<R: Read> Read for OneByte<R> {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let len = buf.len().min(1);
            self.0.read(&mut buf[..len])
        }
    }

    fn read<R: Read>(read: R) -> Result<Vec<Vec<u8>>, String> {
        Blobs::new(read)
            .map(|blob| blob?.into_data())
            .collect::<io::Result<_>>()
            .map_err(|e| e.to_string())
    }

    /// a blob of a file, with one field of data: `tag`, up to 127 bytes long
    fn blob(kind: &str, tag: u8, data: &[u8]) -> Vec<u8> {
        let mut blob = vec![2 << 3, 100, tag << 3 | 2, data.len() as u8];
        blob.extend(data);
        let mut header = vec![1 << 3 | 2, kind.len() as u8];
        header.extend(kind.as_bytes());
        header.extend([3 << 3, blob.len() as u8]);
        let mut file = (header.len() as u32).to_be_bytes().to_vec();
        file.extend(header);
        file.extend(blob);
        file
    }

    #[test]
    fn every_blob_is_read_whatever_the_underlying_reads() {
        let file = std::fs::read("tests/test.pbf").unwrap();
        let all = read(&file[..]).unwrap();
        assert!(all.len() > 1);
        assert_eq!(read(OneByte(&file[..])).unwrap(), all);
    }

    #[test]
    fn blobs_of_other_types_are_skipped() {
        let file = [
            blob("OSMHeader", 1, b"header"),
            blob("Other", 7, b"other"),
            blob("OSMData", 1, b"data"),
        ];
        assert_eq!(read(&file.concat()[..]).unwrap(), vec![b"data".to_vec()]);
    }

    #[test]
    fn a_file_cut_anywhere_inside_a_blob_is_an_error() {
        let header = blob("OSMHeader", 1, b"header");
        let file = [header.clone(), blob("OSMData", 1, b"data")].concat();
        for len in (1..file.len()).filter(|len| *len != header.len()) {
            let error = read(&file[..len]).unwrap_err();
            assert_eq!(
                error, "broken pbf: the file ends in the middle of a blob",
                "{len}"
            );
        }
    }

    #[test]
    fn what_cannot_be_read_is_an_error() {
        let not_pbf = "not an OSM PBF, OSM JSON or OSM XML file";
        assert_eq!(read(&b""[..]).unwrap_err(), "the file is empty");
        assert_eq!(read(&b"any other file"[..]).unwrap_err(), not_pbf);
        assert_eq!(read(&[0; 100][..]).unwrap_err(), not_pbf);
        for (tag, compression) in [(4, "lzma"), (5, "bzip2"), (6, "lz4"), (7, "zstd")] {
            assert_eq!(
                read(&blob("OSMData", tag, b"data")[..]).unwrap_err(),
                format!("pbf compressed with {compression}: only zlib is supported")
            );
        }
        let error = read(&blob("OSMData", 3, b"not zlib")[..]).unwrap_err();
        assert!(error.starts_with("broken pbf: bad zlib data"), "{}", error);
    }
}
