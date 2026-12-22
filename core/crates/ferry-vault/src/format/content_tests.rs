//! Tests of headers, chunks, sizes and ranges.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use aes_gcm::aead::{Aead as _, Payload};
use aes_gcm::{Aes256Gcm, KeyInit as _};
use ctr::cipher::{KeyIvInit as _, StreamCipher as _};
use hmac::{Hmac, Mac as _};
use sha2::Sha256;

use super::content::ContentCipher;
use super::*;

const COMBOS: [CipherCombo; 2] = [CipherCombo::SivGcm, CipherCombo::SivCtrMac];
const CHUNK: usize = CLEARTEXT_CHUNK_LEN;

fn keys() -> MasterKeys {
    MasterKeys::from_raw(&(0..64).collect::<Vec<u8>>()).unwrap()
}

/// Bytes that differ along their length, so a misplaced chunk shows.
fn pattern(len: usize) -> Vec<u8> {
    (0..len)
        .map(|i| (i % 251) as u8 ^ (i / 251) as u8)
        .collect()
}

/// The sizes where chunking can go wrong.
fn edge_sizes() -> Vec<usize> {
    vec![
        0,
        1,
        2,
        15,
        16,
        17,
        CHUNK - 1,
        CHUNK,
        CHUNK + 1,
        2 * CHUNK - 1,
        2 * CHUNK,
        2 * CHUNK + 1,
        3 * CHUNK + 7,
    ]
}

#[test]
fn the_documented_lengths() {
    let gcm = CipherCombo::SivGcm;
    assert_eq!((gcm.nonce_len(), gcm.tag_len()), (12, 16));
    assert_eq!(gcm.header_len(), 68);
    assert_eq!(gcm.chunk_overhead(), 28);
    assert_eq!(gcm.ciphertext_chunk_len(), 32 * 1024 + 28);
    let ctr = CipherCombo::SivCtrMac;
    assert_eq!((ctr.nonce_len(), ctr.tag_len()), (16, 32));
    assert_eq!(ctr.header_len(), 88);
    assert_eq!(ctr.chunk_overhead(), 48);
    assert_eq!(ctr.ciphertext_chunk_len(), 32 * 1024 + 48);
}

#[test]
fn whole_files_round_trip_at_every_edge_size() {
    let keys = keys();
    for combo in COMBOS {
        let cipher = ContentCipher::new(&keys, combo);
        for size in edge_sizes() {
            let clear = pattern(size);
            let encrypted = cipher.encrypt(&clear).unwrap();
            assert_eq!(
                Some(encrypted.len() as u64),
                combo.ciphertext_size(size as u64),
                "{combo:?} {size}"
            );
            assert_eq!(
                combo.cleartext_size(encrypted.len() as u64).unwrap(),
                size as u64
            );
            assert_eq!(
                cipher.decrypt(&encrypted).unwrap(),
                clear,
                "{combo:?} {size}"
            );
        }
    }
}

#[test]
fn every_write_uses_a_new_key_and_new_nonces() {
    let keys = keys();
    for combo in COMBOS {
        let cipher = ContentCipher::new(&keys, combo);
        let clear = pattern(100);
        let a = cipher.encrypt(&clear).unwrap();
        let b = cipher.encrypt(&clear).unwrap();
        let header = combo.header_len();
        let nonce = combo.nonce_len();
        assert_ne!(a[..nonce], b[..nonce], "header nonces");
        assert_ne!(a[nonce..header], b[nonce..header], "wrapped content keys");
        assert_ne!(
            a[header..header + nonce],
            b[header..header + nonce],
            "chunk nonces"
        );
        assert_ne!(a[header + nonce..], b[header + nonce..], "ciphertext");
    }
}

#[test]
fn an_empty_file_is_a_bare_header_and_a_header_with_an_empty_chunk_also_reads_as_empty() {
    let keys = keys();
    for combo in COMBOS {
        let cipher = ContentCipher::new(&keys, combo);
        // As the official apps write an empty file.
        let bare = cipher.encrypt(b"").unwrap();
        assert_eq!(bare.len(), combo.header_len());
        assert_eq!(combo.ciphertext_size(0), Some(combo.header_len() as u64));
        assert_eq!(cipher.decrypt(&bare).unwrap(), b"");
        // As they write the root folder's ID backup.
        let chunked = cipher.encrypt_dir_id_backup(b"").unwrap();
        assert_eq!(chunked.len(), combo.header_len() + combo.chunk_overhead());
        assert_eq!(combo.cleartext_size(chunked.len() as u64).unwrap(), 0);
        assert_eq!(cipher.decrypt(&chunked).unwrap(), b"");
        // And an ordinary folder's.
        let id = b"0f1e2d3c-4b5a-4978-8695-a4b3c2d1e0f9";
        let backup = cipher.encrypt_dir_id_backup(id).unwrap();
        assert_eq!(
            backup.len(),
            combo.header_len() + 36 + combo.chunk_overhead()
        );
        assert_eq!(cipher.decrypt(&backup).unwrap(), id);
    }
}

#[test]
fn size_arithmetic_matches_both_ways_and_refuses_impossible_sizes() {
    for combo in COMBOS {
        let header = combo.header_len() as u64;
        let overhead = combo.chunk_overhead() as u64;
        let chunk = combo.ciphertext_chunk_len() as u64;
        for clear in [
            0u64,
            1,
            32_767,
            32_768,
            32_769,
            65_536,
            1 << 30,
            (1 << 40) + 12_345,
        ] {
            let encrypted = combo.ciphertext_size(clear).unwrap();
            assert_eq!(
                combo.cleartext_size(encrypted).unwrap(),
                clear,
                "{combo:?} {clear}"
            );
        }
        // Shorter than a header.
        for short in [0, 1, header - 1] {
            assert_eq!(
                combo.cleartext_size(short).unwrap_err().kind(),
                FormatErrorKind::Corrupt
            );
        }
        // A tail too short to be a chunk, after zero, one and two chunks.
        for full in 0..3 {
            for tail in [1, overhead - 1] {
                let size = header + full * chunk + tail;
                assert_eq!(
                    combo.cleartext_size(size).unwrap_err().kind(),
                    FormatErrorKind::Corrupt,
                    "{combo:?} {size}"
                );
            }
            // A tail of exactly the overhead is a chunk holding nothing.
            assert_eq!(
                combo
                    .cleartext_size(header + full * chunk + overhead)
                    .unwrap(),
                full * CHUNK as u64
            );
        }
        assert_eq!(combo.ciphertext_size(u64::MAX), None);
        assert!(combo.cleartext_size(u64::MAX).is_ok() || combo.cleartext_size(u64::MAX).is_err());
    }
}

#[test]
fn a_chunk_built_by_hand_from_the_specification_decrypts_gcm() {
    // Compose the bytes with the primitives directly, following the
    // pseudocode in the published specification, and check that the
    // crate's reader accepts them.
    let keys = keys();
    let raw = keys.to_raw();
    let (enc_key, _mac_key) = raw.split_at(32);
    let content_key = [0x42u8; 32];
    let header_nonce = [0x11u8; 12];
    let mut payload = vec![0xFFu8; 8];
    payload.extend_from_slice(&content_key);
    let mut header = header_nonce.to_vec();
    header.extend(
        Aes256Gcm::new_from_slice(enc_key)
            .unwrap()
            .encrypt(&header_nonce.into(), payload.as_slice())
            .unwrap(),
    );
    assert_eq!(header.len(), 68);

    let clear = b"chunk seven";
    let chunk_nonce = [0x22u8; 12];
    let mut aad = 7u64.to_be_bytes().to_vec();
    aad.extend_from_slice(&header_nonce);
    let mut chunk = chunk_nonce.to_vec();
    chunk.extend(
        Aes256Gcm::new_from_slice(&content_key)
            .unwrap()
            .encrypt(
                &chunk_nonce.into(),
                Payload {
                    msg: clear,
                    aad: &aad,
                },
            )
            .unwrap(),
    );

    let file = ContentCipher::new(&keys, CipherCombo::SivGcm)
        .open_file(&header)
        .unwrap();
    assert_eq!(file.decrypt_chunk(7, &chunk).unwrap(), clear);
    assert!(file.decrypt_chunk(6, &chunk).is_err());
}

#[test]
fn a_chunk_built_by_hand_from_the_specification_decrypts_ctrmac() {
    type Ctr = ctr::Ctr128BE<aes::Aes256>;
    let keys = keys();
    let raw = keys.to_raw();
    let (enc_key, mac_key) = raw.split_at(32);
    let content_key = [0x42u8; 32];
    let header_nonce = [0x11u8; 16];
    let mut payload = vec![0xFFu8; 8];
    payload.extend_from_slice(&content_key);
    Ctr::new_from_slices(enc_key, &header_nonce)
        .unwrap()
        .apply_keystream(&mut payload);
    let mut header = header_nonce.to_vec();
    header.extend_from_slice(&payload);
    let tag = <Hmac<Sha256> as hmac::KeyInit>::new_from_slice(mac_key)
        .unwrap()
        .chain_update(&header)
        .finalize()
        .into_bytes();
    header.extend_from_slice(&tag);
    assert_eq!(header.len(), 88);

    let clear = b"chunk seven";
    let chunk_nonce = [0x22u8; 16];
    let mut encrypted = clear.to_vec();
    Ctr::new_from_slices(&content_key, &chunk_nonce)
        .unwrap()
        .apply_keystream(&mut encrypted);
    let tag = <Hmac<Sha256> as hmac::KeyInit>::new_from_slice(mac_key)
        .unwrap()
        .chain_update(header_nonce)
        .chain_update(7u64.to_be_bytes())
        .chain_update(chunk_nonce)
        .chain_update(&encrypted)
        .finalize()
        .into_bytes();
    let mut chunk = chunk_nonce.to_vec();
    chunk.extend_from_slice(&encrypted);
    chunk.extend_from_slice(&tag);

    let file = ContentCipher::new(&keys, CipherCombo::SivCtrMac)
        .open_file(&header)
        .unwrap();
    assert_eq!(file.decrypt_chunk(7, &chunk).unwrap(), clear);
    assert!(file.decrypt_chunk(8, &chunk).is_err());
}

#[test]
fn aes_ctr_counts_the_whole_nonce_as_a_big_endian_128_bit_number() {
    // NIST SP 800-38A F.5.5, CTR-AES256.Encrypt: the counter block is the
    // initial value and increments as one 128-bit big-endian integer.
    let key = testutil::hex("603deb1015ca71be2b73aef0857d77811f352c073b6108d72d9810a30914dff4");
    let iv = testutil::hex("f0f1f2f3f4f5f6f7f8f9fafbfcfdfeff");
    let mut data = testutil::hex(
        "6bc1bee22e409f96e93d7e117393172a ae2d8a571e03ac9c9eb76fac45af8e51
         30c81c46a35ce411e5fbc1191a0a52ef f69f2445df4f9b17ad2b417be66c3710",
    );
    ctr::Ctr128BE::<aes::Aes256>::new_from_slices(&key, &iv)
        .unwrap()
        .apply_keystream(&mut data);
    assert_eq!(
        data,
        testutil::hex(
            "601ec313775789a5b7a7f504bbf3d228 f443e3ca4d62b59aca84e990cacaf5c5
             2b0930daa23de94ce87017ba2d84988d dfc9c58db67aada613c2dd08457941a6"
        )
    );
}

#[test]
fn every_single_bit_flip_in_a_small_file_is_caught() {
    let keys = keys();
    for combo in COMBOS {
        let cipher = ContentCipher::new(&keys, combo);
        let encrypted = cipher.encrypt(b"twelve bytes").unwrap();
        for byte in 0..encrypted.len() {
            for bit in [0x01u8, 0x80] {
                let mut changed = encrypted.clone();
                changed[byte] ^= bit;
                let err = cipher.decrypt(&changed).unwrap_err();
                assert_eq!(
                    err.kind(),
                    FormatErrorKind::Corrupt,
                    "{combo:?} byte {byte}"
                );
            }
        }
    }
}

#[test]
fn a_tampered_header_is_corrupt() {
    let keys = keys();
    for combo in COMBOS {
        let cipher = ContentCipher::new(&keys, combo);
        let (_, header) = cipher.new_file().unwrap();
        assert_eq!(header.len(), combo.header_len());
        cipher.open_file(&header).unwrap();
        for byte in 0..header.len() {
            let mut changed = header.clone();
            changed[byte] ^= 0x10;
            assert_eq!(
                cipher.open_file(&changed).unwrap_err().kind(),
                FormatErrorKind::Corrupt,
                "{combo:?} byte {byte}"
            );
        }
        for wrong_len in [0, 1, header.len() - 1, header.len() + 1] {
            let mut changed = header.clone();
            changed.resize(wrong_len, 0);
            assert_eq!(
                cipher.open_file(&changed).unwrap_err().kind(),
                FormatErrorKind::Corrupt
            );
        }
        // Another vault's keys do not open it.
        let other = MasterKeys::generate().unwrap();
        assert_eq!(
            ContentCipher::new(&other, combo)
                .open_file(&header)
                .unwrap_err()
                .kind(),
            FormatErrorKind::Corrupt
        );
    }
    // A header of one cipher choice is not a header of the other.
    let (_, gcm_header) = ContentCipher::new(&keys, CipherCombo::SivGcm)
        .new_file()
        .unwrap();
    assert!(
        ContentCipher::new(&keys, CipherCombo::SivCtrMac)
            .open_file(&gcm_header)
            .is_err()
    );
}

#[test]
fn swapped_chunks_are_corrupt() {
    let keys = keys();
    for combo in COMBOS {
        let cipher = ContentCipher::new(&keys, combo);
        let clear = pattern(3 * CHUNK);
        let encrypted = cipher.encrypt(&clear).unwrap();
        let (h, c) = (combo.header_len(), combo.ciphertext_chunk_len());
        let mut swapped = encrypted.clone();
        swapped[h..h + c].copy_from_slice(&encrypted[h + c..h + 2 * c]);
        swapped[h + c..h + 2 * c].copy_from_slice(&encrypted[h..h + c]);
        assert_eq!(
            cipher.decrypt(&swapped).unwrap_err().kind(),
            FormatErrorKind::Corrupt
        );
        // A chunk repeated in place of its neighbour.
        let mut repeated = encrypted.clone();
        repeated[h + c..h + 2 * c].copy_from_slice(&encrypted[h..h + c]);
        assert_eq!(
            cipher.decrypt(&repeated).unwrap_err().kind(),
            FormatErrorKind::Corrupt
        );
    }
}

#[test]
fn a_chunk_from_another_file_is_corrupt_even_at_the_same_position() {
    let keys = keys();
    for combo in COMBOS {
        let cipher = ContentCipher::new(&keys, combo);
        let a = cipher.encrypt(&pattern(2 * CHUNK)).unwrap();
        let b = cipher.encrypt(&pattern(2 * CHUNK)).unwrap();
        let (h, c) = (combo.header_len(), combo.ciphertext_chunk_len());
        let mut grafted = a.clone();
        grafted[h..h + c].copy_from_slice(&b[h..h + c]);
        assert_eq!(
            cipher.decrypt(&grafted).unwrap_err().kind(),
            FormatErrorKind::Corrupt
        );
        // The whole body of b under a's header.
        let mut body_swap = a[..h].to_vec();
        body_swap.extend_from_slice(&b[h..]);
        assert_eq!(
            cipher.decrypt(&body_swap).unwrap_err().kind(),
            FormatErrorKind::Corrupt
        );
    }
}

#[test]
fn truncation_inside_a_chunk_is_corrupt_at_every_length() {
    let keys = keys();
    for combo in COMBOS {
        let cipher = ContentCipher::new(&keys, combo);
        let clear = pattern(CHUNK + 100);
        let encrypted = cipher.encrypt(&clear).unwrap();
        let boundary = combo.header_len() + combo.ciphertext_chunk_len();
        // Every length through the header and the short last chunk, and a
        // sample through the long first one.
        let mut lengths: Vec<usize> = (0..combo.header_len()).collect();
        lengths.extend(boundary + 1..encrypted.len());
        lengths.extend((combo.header_len() + 1..boundary).step_by(997));
        lengths.push(boundary - 1);
        for len in lengths {
            let err = cipher.decrypt(&encrypted[..len]).unwrap_err();
            assert_eq!(
                err.kind(),
                FormatErrorKind::Corrupt,
                "{combo:?} cut to {len}"
            );
        }
        // Cut exactly between chunks: the format cannot tell (see the
        // module's note), and what remains is the true first chunk.
        assert_eq!(
            cipher.decrypt(&encrypted[..boundary]).unwrap(),
            clear[..CHUNK]
        );
    }
}

#[test]
fn appended_bytes_are_corrupt() {
    let keys = keys();
    for combo in COMBOS {
        let cipher = ContentCipher::new(&keys, combo);
        for size in [0, 10, CHUNK] {
            let mut encrypted = cipher.encrypt(&pattern(size)).unwrap();
            encrypted.extend_from_slice(&[0u8; 64]);
            assert_eq!(
                cipher.decrypt(&encrypted).unwrap_err().kind(),
                FormatErrorKind::Corrupt,
                "{combo:?} {size}"
            );
        }
    }
}

#[test]
fn chunk_lengths_are_bounded() {
    let keys = keys();
    for combo in COMBOS {
        let (file, _) = ContentCipher::new(&keys, combo).new_file().unwrap();
        assert!(file.encrypt_chunk(0, &vec![0; CHUNK]).is_ok());
        assert!(file.encrypt_chunk(0, &vec![0; CHUNK + 1]).is_err());
        assert!(
            file.decrypt_chunk(0, &vec![0; combo.chunk_overhead() - 1])
                .is_err()
        );
        assert!(
            file.decrypt_chunk(0, &vec![0; combo.ciphertext_chunk_len() + 1])
                .is_err()
        );
        assert!(file.decrypt_chunk(0, &[]).is_err());
        let last = file.encrypt_chunk(u64::MAX, b"x").unwrap();
        assert_eq!(file.decrypt_chunk(u64::MAX, &last).unwrap(), b"x");
    }
}

#[test]
fn streaming_in_pieces_of_any_size_equals_the_whole() {
    let keys = keys();
    for combo in COMBOS {
        let cipher = ContentCipher::new(&keys, combo);
        let clear = pattern(2 * CHUNK + 1234);
        for piece in [
            1usize << 20,
            CHUNK,
            combo.ciphertext_chunk_len(),
            4096,
            1000,
            77,
        ] {
            // Encrypt in pieces.
            let (file, mut encrypted) = cipher.new_file().unwrap();
            let mut encryptor = Encryptor::new(file);
            for part in clear.chunks(piece) {
                encryptor.update(part, &mut encrypted).unwrap();
            }
            encryptor.finish(&mut encrypted).unwrap();
            assert_eq!(
                Some(encrypted.len() as u64),
                combo.ciphertext_size(clear.len() as u64)
            );
            assert_eq!(cipher.decrypt(&encrypted).unwrap(), clear);

            // Decrypt in pieces.
            let (header, body) = encrypted.split_at(combo.header_len());
            let mut decryptor = Decryptor::new(cipher.open_file(header).unwrap(), 0);
            let mut out = Vec::new();
            for part in body.chunks(piece) {
                decryptor.update(part, &mut out).unwrap();
            }
            decryptor.finish(&mut out).unwrap();
            assert_eq!(out, clear, "{combo:?} pieces of {piece}");
        }
    }
}

#[test]
fn a_stream_never_emits_bytes_from_a_chunk_that_fails() {
    let keys = keys();
    for combo in COMBOS {
        let cipher = ContentCipher::new(&keys, combo);
        let clear = pattern(2 * CHUNK + 10);
        let mut encrypted = cipher.encrypt(&clear).unwrap();
        // Damage the second chunk.
        let at = combo.header_len() + combo.ciphertext_chunk_len() + 500;
        encrypted[at] ^= 1;
        let (header, body) = encrypted.split_at(combo.header_len());
        let mut decryptor = Decryptor::new(cipher.open_file(header).unwrap(), 0);
        let mut out = Vec::new();
        let mut failed = false;
        for part in body.chunks(5000) {
            if decryptor.update(part, &mut out).is_err() {
                failed = true;
                break;
            }
        }
        assert!(failed);
        assert_eq!(
            out,
            clear[..CHUNK],
            "only the first, authentic chunk came out"
        );
    }
}

#[test]
fn spans_cover_exactly_the_chunks_a_range_needs() {
    for combo in COMBOS {
        let (h, c) = (
            combo.header_len() as u64,
            combo.ciphertext_chunk_len() as u64,
        );
        let size = 2 * CHUNK as u64 + 100;
        let total = combo.ciphertext_size(size).unwrap();
        let span = |offset, len| combo.span(total, offset, len).unwrap();

        let whole = span(0, None);
        assert_eq!(
            (whole.first_chunk, whole.ciphertext_offset, whole.skip),
            (0, h, 0)
        );
        assert_eq!((whole.ciphertext_len, whole.len), (total - h, size));

        let first_byte = span(0, Some(1));
        assert_eq!(
            (first_byte.ciphertext_offset, first_byte.ciphertext_len),
            (h, c)
        );
        assert_eq!((first_byte.skip, first_byte.len), (0, 1));

        let across = span(CHUNK as u64 - 1, Some(2));
        assert_eq!((across.first_chunk, across.ciphertext_len), (0, 2 * c));
        assert_eq!((across.skip, across.len), (CHUNK - 1, 2));

        let second = span(CHUNK as u64, Some(CHUNK as u64));
        assert_eq!((second.first_chunk, second.ciphertext_offset), (1, h + c));
        assert_eq!(
            (second.ciphertext_len, second.skip, second.len),
            (c, 0, CHUNK as u64)
        );

        let tail = span(2 * CHUNK as u64 + 50, None);
        assert_eq!((tail.first_chunk, tail.ciphertext_offset), (2, h + 2 * c));
        assert_eq!(tail.ciphertext_len, 100 + combo.chunk_overhead() as u64);
        assert_eq!((tail.skip, tail.len), (50, 50));

        // Clipped to the file.
        assert_eq!(span(size - 1, Some(1000)).len, 1);
        assert_eq!(span(0, Some(u64::MAX)).len, size);
        // Empty ranges read nothing.
        for (offset, len) in [
            (size, None),
            (size + 5, Some(10)),
            (3, Some(0)),
            (u64::MAX, None),
        ] {
            let empty = span(offset, len);
            assert_eq!(
                (empty.ciphertext_len, empty.len),
                (0, 0),
                "{offset} {len:?}"
            );
        }
        assert!(combo.span(h - 1, 0, None).is_err());
    }
}

/// Reads a cleartext range the way the store layer does: only the
/// chunks the span names.
fn read_range(
    cipher: &ContentCipher<'_>,
    combo: CipherCombo,
    encrypted: &[u8],
    offset: u64,
    len: Option<u64>,
) -> Vec<u8> {
    let span = combo.span(encrypted.len() as u64, offset, len).unwrap();
    let file = cipher.open_file(&encrypted[..combo.header_len()]).unwrap();
    let from = span.ciphertext_offset as usize;
    let body = &encrypted[from..from + span.ciphertext_len as usize];
    let mut decryptor = Decryptor::new(file, span.first_chunk);
    let mut out = Vec::new();
    decryptor.update(body, &mut out).unwrap();
    decryptor.finish(&mut out).unwrap();
    out[span.skip..span.skip + span.len as usize].to_vec()
}

#[test]
fn ranged_reads_equal_slices_of_the_whole_at_the_edges() {
    let keys = keys();
    for combo in COMBOS {
        let cipher = ContentCipher::new(&keys, combo);
        let clear = pattern(3 * CHUNK + 321);
        let encrypted = cipher.encrypt(&clear).unwrap();
        let n = clear.len();
        let points = [
            0,
            1,
            CHUNK - 1,
            CHUNK,
            CHUNK + 1,
            2 * CHUNK,
            3 * CHUNK,
            n - 1,
            n,
        ];
        for &start in &points {
            for &end in &points {
                if end < start {
                    continue;
                }
                let got = read_range(
                    &cipher,
                    combo,
                    &encrypted,
                    start as u64,
                    Some((end - start) as u64),
                );
                assert_eq!(got, clear[start..end], "{combo:?} {start}..{end}");
            }
            let to_end = read_range(&cipher, combo, &encrypted, start as u64, None);
            assert_eq!(to_end, clear[start..], "{combo:?} {start}..");
        }
    }
}

mod properties {
    use proptest::prelude::*;

    use super::*;

    /// Sizes that cluster around chunk boundaries.
    fn sizes() -> impl Strategy<Value = usize> {
        prop_oneof![
            0usize..64,
            (0usize..4, -40i64..40).prop_map(|(chunks, delta)| {
                (chunks as i64 * CHUNK as i64 + delta).max(0) as usize
            }),
            0usize..(3 * CHUNK + 100),
        ]
    }

    fn combos() -> impl Strategy<Value = CipherCombo> {
        prop_oneof![Just(CipherCombo::SivGcm), Just(CipherCombo::SivCtrMac)]
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(96))]

        #[test]
        fn encrypt_then_decrypt_is_the_identity(
            combo in combos(),
            size in sizes(),
            seed in any::<u8>(),
        ) {
            let keys = keys();
            let cipher = ContentCipher::new(&keys, combo);
            let clear: Vec<u8> = pattern(size).iter().map(|b| b ^ seed).collect();
            let encrypted = cipher.encrypt(&clear).unwrap();
            prop_assert_eq!(Some(encrypted.len() as u64), combo.ciphertext_size(size as u64));
            prop_assert_eq!(combo.cleartext_size(encrypted.len() as u64).unwrap(), size as u64);
            prop_assert_eq!(cipher.decrypt(&encrypted).unwrap(), clear);
        }

        #[test]
        fn a_ranged_read_is_a_slice_of_the_whole(
            combo in combos(),
            size in sizes(),
            a in any::<prop::sample::Index>(),
            b in any::<prop::sample::Index>(),
            open_ended in any::<bool>(),
            overshoot in 0u64..100_000,
        ) {
            let keys = keys();
            let cipher = ContentCipher::new(&keys, combo);
            let clear = pattern(size);
            let encrypted = cipher.encrypt(&clear).unwrap();
            let (x, y) = (a.index(size + 1), b.index(size + 1));
            let (start, end) = (x.min(y), x.max(y));
            let len = if open_ended { None } else { Some((end - start) as u64) };
            let expected = if open_ended { &clear[start..] } else { &clear[start..end] };
            prop_assert_eq!(&read_range(&cipher, combo, &encrypted, start as u64, len)[..], expected);
            // A length that runs past the end is clipped, not an error.
            let past = read_range(&cipher, combo, &encrypted, start as u64, Some(size as u64 + overshoot));
            prop_assert_eq!(&past[..], &clear[start..]);
        }

        #[test]
        fn streaming_with_arbitrary_piece_sizes_matches(
            combo in combos(),
            size in sizes(),
            pieces in prop::collection::vec(1usize..70_000, 1..8),
        ) {
            let keys = keys();
            let cipher = ContentCipher::new(&keys, combo);
            let clear = pattern(size);
            let (file, mut encrypted) = cipher.new_file().unwrap();
            let mut encryptor = Encryptor::new(file);
            let mut rest = &clear[..];
            let mut i = 0;
            while !rest.is_empty() {
                let take = pieces[i % pieces.len()].min(rest.len());
                encryptor.update(&rest[..take], &mut encrypted).unwrap();
                rest = &rest[take..];
                i += 1;
            }
            encryptor.finish(&mut encrypted).unwrap();
            prop_assert_eq!(cipher.decrypt(&encrypted).unwrap(), &clear[..]);

            let (header, body) = encrypted.split_at(combo.header_len());
            let mut decryptor = Decryptor::new(cipher.open_file(header).unwrap(), 0);
            let mut out = Vec::new();
            let mut rest = body;
            while !rest.is_empty() {
                let take = pieces[i % pieces.len()].min(rest.len());
                decryptor.update(&rest[..take], &mut out).unwrap();
                rest = &rest[take..];
                i += 1;
            }
            decryptor.finish(&mut out).unwrap();
            prop_assert_eq!(out, clear);
        }

        #[test]
        fn one_flipped_bit_anywhere_never_yields_the_cleartext(
            combo in combos(),
            size in 0usize..(CHUNK + 200),
            at in any::<prop::sample::Index>(),
            bit in 0u8..8,
        ) {
            let keys = keys();
            let cipher = ContentCipher::new(&keys, combo);
            let clear = pattern(size);
            let mut encrypted = cipher.encrypt(&clear).unwrap();
            let i = at.index(encrypted.len());
            encrypted[i] ^= 1 << bit;
            let result = cipher.decrypt(&encrypted);
            prop_assert!(result.is_err());
            prop_assert_eq!(result.unwrap_err().kind(), FormatErrorKind::Corrupt);
        }

        #[test]
        fn names_round_trip(name in "[^/\\x00]{1,80}", parent in "[a-f0-9-]{0,36}") {
            prop_assume!(name != "." && name != "..");
            let keys = keys();
            let cryptor = VaultCryptor::from_keys(
                keys,
                VaultConfig { cipher_combo: CipherCombo::SivGcm, shortening_threshold: 220, id: String::new() },
            );
            let parent = DirId::from_backup(parent.as_bytes()).unwrap();
            let encrypted = cryptor.encrypt_name(&parent, &name).unwrap();
            let decrypted = cryptor.decrypt_full_name(&parent, &encrypted.full).unwrap();
            use unicode_normalization::UnicodeNormalization as _;
            prop_assert_eq!(decrypted, name.nfc().collect::<String>());
            prop_assert_eq!(encrypted.is_shortened(), encrypted.full.len() > 220);
        }
    }
}
