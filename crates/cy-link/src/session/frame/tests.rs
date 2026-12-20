use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use tokio::io::{AsyncReadExt, AsyncWriteExt, duplex};

use super::{
    CHUNK, FrameError, MAX_BODY, MAX_RECORD, RecordKind, RecordReader, RecordWriter, TAG_LEN,
    bucket, write_frame,
};
use crate::session::testing::transports;

/// The bytes a padded record of `size` takes on the wire.
fn on_wire(size: usize) -> usize {
    size + size.div_ceil(CHUNK) * (TAG_LEN + 2)
}

#[test]
fn records_are_padded_to_a_few_sizes() {
    let cases = [
        (5, 256),
        (256, 256),
        (257, 1024),
        (1024, 1024),
        (1025, 4096),
        (4097, 8192),
        (70_000, 131_072),
        (MAX_RECORD, MAX_RECORD),
    ];

    for (len, padded) in cases {
        assert_eq!(bucket(len), Some(padded), "{len}");
    }
    assert_eq!(bucket(MAX_RECORD + 1), None);
}

#[tokio::test]
async fn records_travel_padded_and_arrive_whole() {
    let (sending, _) = transports().await;
    let traffic = Arc::new(AtomicU64::new(0));
    let (ours, mut wire) = duplex(1 << 21);
    let mut writer = RecordWriter::new(ours, Arc::new(sending), Arc::clone(&traffic));

    let mut sizes = Vec::new();
    for len in [0usize, 100, 300, 5_000, 70_000] {
        writer
            .write(RecordKind::Data, &vec![0x5a; len])
            .await
            .unwrap();
        let mut raw = vec![0u8; on_wire(bucket(5 + len).unwrap())];
        wire.read_exact(&mut raw).await.unwrap();
        sizes.push(raw.len());
    }

    assert_eq!(sizes, vec![274, 274, 1042, 8210, 131_126]);
    assert_eq!(
        traffic.load(Ordering::Relaxed),
        u64::try_from(sizes.iter().sum::<usize>()).unwrap()
    );
}

#[tokio::test]
async fn every_kind_survives_the_trip() {
    let (sending, receiving) = transports().await;
    let traffic = Arc::new(AtomicU64::new(0));
    let (ours, theirs) = duplex(1 << 21);
    let mut writer = RecordWriter::new(ours, Arc::new(sending), Arc::clone(&traffic));
    let mut reader = RecordReader::new(theirs, Arc::new(receiving), Arc::clone(&traffic));
    let kinds = [
        RecordKind::Hello,
        RecordKind::Members,
        RecordKind::Keys,
        RecordKind::Data,
        RecordKind::Heartbeat,
        RecordKind::Close,
    ];

    for (index, kind) in kinds.into_iter().enumerate() {
        let body = vec![u8::try_from(index).unwrap(); index * 700];
        writer.write(kind, &body).await.unwrap();
        let record = reader.read().await.unwrap();
        assert_eq!(record.kind, kind);
        assert_eq!(*record.body, body);
    }
    let large = vec![7u8; MAX_BODY];
    writer.write(RecordKind::Data, &large).await.unwrap();
    assert_eq!(*reader.read().await.unwrap().body, large);
    assert!(matches!(
        writer.write(RecordKind::Data, &vec![0; MAX_BODY + 1]).await,
        Err(FrameError::TooLarge)
    ));
    writer.shutdown().await;
    assert!(matches!(reader.read().await, Err(FrameError::Io(_))));
}

/// What a reader makes of one Noise message sealing `plain`.
async fn read_sealed(plain: &[u8]) -> Result<super::Record, FrameError> {
    let (sending, receiving) = transports().await;
    let mut sealed = vec![0u8; plain.len() + TAG_LEN];
    let len = sending.write_message(0, plain, &mut sealed).unwrap();
    let (mut feed, theirs) = duplex(1 << 16);
    write_frame(&mut feed, &sealed[..len]).await.unwrap();
    let mut reader = RecordReader::new(theirs, Arc::new(receiving), Arc::default());
    reader.read().await
}

#[tokio::test]
async fn malformed_records_are_refused() {
    let record = |kind: u8, len: u32, size: usize, pad: u8| {
        let mut plain = vec![pad; size];
        plain[0] = kind;
        plain[1..5].copy_from_slice(&len.to_be_bytes());
        plain[5..5 + usize::try_from(len).unwrap().min(size - 5)].fill(0x41);
        plain
    };

    assert!(read_sealed(&record(4, 3, 256, 0)).await.is_ok());
    for (plain, why) in [
        (record(9, 3, 256, 0), "unknown kind"),
        (record(4, 3, 256, 1), "padding not zero"),
        (record(4, 300, 256, 0), "length beyond the padding"),
        (record(4, 3, 1024, 0), "padded too much"),
        (record(4, u32::MAX, 256, 0), "too large"),
        (vec![4, 0], "shorter than a header"),
    ] {
        assert!(read_sealed(&plain).await.is_err(), "{why}");
    }
}

#[tokio::test]
async fn a_changed_frame_is_detected() {
    let (sending, receiving) = transports().await;
    let (ours, mut wire) = duplex(1 << 16);
    let mut writer = RecordWriter::new(ours, Arc::new(sending), Arc::default());
    writer
        .write(RecordKind::Data, b"lorem ipsum")
        .await
        .unwrap();
    let mut raw = vec![0u8; on_wire(256)];
    wire.read_exact(&mut raw).await.unwrap();
    raw[40] ^= 1;
    let (mut feed, theirs) = duplex(1 << 16);
    feed.write_all(&raw).await.unwrap();
    let mut reader = RecordReader::new(theirs, Arc::new(receiving), Arc::default());

    assert!(matches!(reader.read().await, Err(FrameError::Tampered)));
}
