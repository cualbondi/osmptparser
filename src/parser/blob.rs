//! The blobs of a pbf file, with the errors of `osm_pbf_iter` in the words of this crate.
use std::io::{self, BufRead, ErrorKind};

pub(super) use osm_pbf_iter::Blob;
use osm_pbf_iter::BlobReader;

use super::osm::invalid;

/// The data of a blob, decompressed
pub(super) fn into_data(blob: Blob) -> io::Result<Vec<u8>> {
    blob.try_into_data()
        .map_err(|e| invalid(format!("broken pbf: {e}")))
}

/// Iterates over the `OSMData` blobs of a pbf file. The ones of other types are skipped
pub(super) struct Blobs<R>(BlobReader<R>);

impl<R: BufRead> Blobs<R> {
    pub(super) fn new(mut read: R) -> io::Result<Self> {
        if read.fill_buf()?.is_empty() {
            return Err(invalid("the file is empty".to_string()));
        }
        Ok(Blobs(BlobReader::new(read)))
    }
}

impl<R: BufRead> Iterator for Blobs<R> {
    type Item = io::Result<Blob>;

    fn next(&mut self) -> Option<Self::Item> {
        let blob = self.0.try_next().map_err(|e| match e.kind() {
            ErrorKind::UnexpectedEof => truncated(),
            ErrorKind::Unsupported => invalid(format!("pbf {e}: only zlib is supported")),
            ErrorKind::InvalidData => not_pbf(),
            _ => e,
        });
        blob.transpose()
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
    use std::io::{BufReader, Read};

    /// returns at most one byte per `read`, like a `BufReader` at its buffer's edge
    struct OneByte<R>(R);

    impl<R: Read> Read for OneByte<R> {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let len = buf.len().min(1);
            self.0.read(&mut buf[..len])
        }
    }

    fn read<R: Read>(read: R) -> Result<Vec<Vec<u8>>, String> {
        Blobs::new(BufReader::new(read))
            .and_then(|blobs| blobs.map(|blob| into_data(blob?)).collect())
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
        for tag in 4..=7 {
            assert_eq!(
                read(&blob("OSMData", tag, b"data")[..]).unwrap_err(),
                "pbf blob compressed with something other than zlib: only zlib is supported"
            );
        }
        let error = read(&blob("OSMData", 3, b"not zlib")[..]).unwrap_err();
        assert!(error.starts_with("broken pbf: bad zlib data"), "{}", error);
    }
}
