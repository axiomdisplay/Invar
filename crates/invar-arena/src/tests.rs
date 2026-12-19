//! Unit tests for arena, byte arena, and interner behavior.

use crate::{Arena, ArenaWriter, Bytes, Index, Interner, List};
use core::fmt::Write as _;

/// Pushes and reads back elements, checking indices and values.
#[test]
fn push_and_get_round_trip() {
    let mut arena = Arena::new();
    for value in 0..1000u32 {
        let index = arena.try_push(value * 7).expect("push succeeds");
        assert_eq!(index.position(), value);
    }
    for (index, value) in arena.iter() {
        assert_eq!(*value, index.position() * 7);
    }
}

/// Growth across many chunk boundaries keeps index positions dense.
#[test]
fn indices_remain_dense_across_chunks() {
    let mut arena = Arena::new();
    let count = 500_000u32;
    for value in 0..count {
        let index = arena.try_push(value).expect("push succeeds");
        assert_eq!(index.position(), value);
    }
    assert_eq!(arena.len(), count);
    for (index, value) in arena.iter() {
        assert_eq!(*value, index.position());
    }
}

/// An out of range index returns `None` instead of panicking.
#[test]
fn get_rejects_out_of_range() {
    let mut arena = Arena::<u32>::new();
    let index = arena.try_push(1).expect("push succeeds");
    let beyond = Index {
        idx: 99,
        _marker: core::marker::PhantomData,
    };
    assert!(arena.get(beyond).is_none());
    assert_eq!(arena.get(index), Some(&1));
    assert!(arena.get_mut(beyond).is_none());
}

/// A list over pushed elements resolves exactly those elements.
#[test]
fn list_resolves_pushed_run() {
    let mut arena = Arena::new();
    let start = arena.next_index();
    let mut pushed = 0u32;
    for value in 0..50 {
        arena.try_push(value * 3).expect("push succeeds");
        pushed += 1;
    }
    let list = List::<u32>::from_positions(start, pushed);
    let collected: Vec<u32> = arena.iter_list(list).map(|(_, value)| *value).collect();
    let expected: Vec<u32> = (0..50).map(|value| value * 3).collect();
    assert_eq!(collected, expected);
}

/// Empty lists resolve to no elements.
#[test]
fn empty_list_is_empty() {
    let list = List::<u32>::from_positions(
        Index {
            idx: 0,
            _marker: core::marker::PhantomData,
        },
        0,
    );
    assert!(list.is_empty());
    assert_eq!(list.len(), 0);
}

/// Every pushed element is destroyed exactly once when the arena drops.
#[test]
fn drop_runs_once_per_element() {
    use std::cell::Cell;
    thread_local! {
        static DROPS: Cell<u32> = const { Cell::new(0) };
    }
    struct DropCounter {
        _padding: u64,
    }
    impl Drop for DropCounter {
        fn drop(&mut self) {
            DROPS.with(|drops| drops.set(drops.get() + 1));
        }
    }
    {
        let mut arena = Arena::new();
        for _ in 0..1000 {
            arena
                .try_push(DropCounter { _padding: 0 })
                .expect("push succeeds");
        }
        // Growth across chunk boundaries is exercised by the count.
        DROPS.with(|drops| assert_eq!(drops.get(), 0));
    }
    DROPS.with(|drops| assert_eq!(drops.get(), 1000));
}

/// Zero sized element types count indices without allocating storage.
#[test]
fn zero_sized_elements_are_counted() {
    let mut arena = Arena::new();
    let first = arena.try_push(()).expect("push succeeds");
    let second = arena.try_push(()).expect("push succeeds");
    assert_ne!(first, second);
    assert_eq!(arena.len(), 2);
    assert!(arena.get(first).is_some());
    assert!(arena.get(second).is_some());
}

/// Appended byte runs stay contiguous and viewable.
#[test]
fn appended_runs_are_contiguous() {
    let mut bytes = Bytes::new();
    let first = bytes.append(b"hello").expect("append succeeds");
    let second = bytes.append(b" invar").expect("append succeeds");
    assert_eq!(bytes.slice(first), Some(&b"hello"[..]));
    assert_eq!(bytes.slice(second), Some(&b" invar"[..]));
    assert_eq!(bytes.len(), 11);
}

/// A run that would span a chunk boundary gets its own chunk.
#[test]
fn large_run_gets_own_chunk() {
    static BIG_RUN: [u8; 100_000] = [7; 100_000];
    let mut bytes = Bytes::new();
    let small = bytes.append(b"abc").expect("append succeeds");
    let big = bytes.append(&BIG_RUN).expect("append succeeds");
    assert_eq!(bytes.slice(small), Some(&b"abc"[..]));
    assert_eq!(bytes.slice(big).map(<[u8]>::len), Some(100_000));
    assert_eq!(bytes.slice(big), Some(&BIG_RUN[..]));
}

/// Runs larger than the chunk limit are rejected.
#[test]
fn oversized_run_is_rejected() {
    static OVERSIZED: [u8; (4 << 20) + 1] = [0; (4 << 20) + 1];
    let mut bytes = Bytes::new();
    let result = bytes.append(&OVERSIZED);
    assert!(result.is_err());
    assert!(bytes.is_empty());
}

/// Empty runs are addressable at the end of the arena.
#[test]
fn empty_run_is_addressable() {
    let mut bytes = Bytes::new();
    bytes.append(b"data").expect("append succeeds");
    let empty = bytes.append(b"").expect("append succeeds");
    assert_eq!(bytes.slice(empty), Some(&[][..]));
}

/// Chunk slices cover every appended byte in order.
#[test]
fn chunk_slices_cover_all_bytes() {
    static FILLER: [u8; 100_000] = [1; 100_000];
    let mut bytes = Bytes::new();
    bytes.append(b"first chunk worth").expect("append succeeds");
    bytes.append(&FILLER).expect("append succeeds");
    bytes.append(b"tail").expect("append succeeds");
    let mut stream = String::new();
    let mut count = 0u32;
    for (_base, slice) in bytes.chunk_slices() {
        count += u32::try_from(slice.len()).expect("chunk sizes are bounded");
        stream.push_str(&String::from_utf8_lossy(slice));
    }
    assert_eq!(count, bytes.len());
    assert_eq!(stream.len(), bytes.len() as usize);
}

/// Interning deduplicates equal strings and resolves every symbol.
#[test]
fn interner_deduplicates() {
    let mut interner = Interner::new();
    let first = interner.intern("ownership").expect("intern succeeds");
    let second = interner.intern("ownership").expect("intern succeeds");
    let other = interner.intern("borrowing").expect("intern succeeds");
    assert_eq!(first, second);
    assert_ne!(first, other);
    assert_eq!(interner.resolve(first), Some("ownership"));
    assert_eq!(interner.resolve(other), Some("borrowing"));
    assert_eq!(interner.lookup("ownership"), Some(first));
    assert_eq!(interner.lookup("missing"), None);
}

/// The interner keeps working across repeated table growth.
#[test]
fn interner_grows_beyond_initial_table() {
    let mut interner = Interner::new();
    let count = 5000;
    for value in 0..count {
        let text = format!("symbol_{value}");
        let symbol = interner.intern(&text).expect("intern succeeds");
        assert_eq!(interner.resolve(symbol), Some(text.as_str()));
    }
    for value in 0..count {
        let text = format!("symbol_{value}");
        assert!(interner.lookup(&text).is_some());
    }
}

/// Arena formatted writing stores rendered text.
#[test]
fn arena_writer_stores_formatted_text() {
    let mut bytes = Bytes::new();
    {
        let mut writer = ArenaWriter::new(&mut bytes);
        core::write!(writer, "value: 42 and yes").expect("write succeeds");
    }
    let whole = bytes
        .chunk_slices()
        .map(|(_base, slice)| String::from_utf8_lossy(slice))
        .collect::<String>();
    assert_eq!(whole, "value: 42 and yes");
}

/// `with_capacity` allocates one chunk that holds the requested count.
#[test]
fn with_capacity_reserves_at_least_the_request() {
    let mut arena = Arena::with_capacity(100).expect("reservation succeeds");
    let start = arena.next_index();
    for value in 0..100u32 {
        arena.try_push(value).expect("push succeeds");
    }
    assert_eq!(start.position(), 0);
    assert_eq!(arena.len(), 100);
}
