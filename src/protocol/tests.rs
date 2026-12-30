use super::{compress, inflate, Packet};
use crate::Stack;
use glam::{IVec3, Vec3};
use std::io::Read;

#[test]
fn login_and_chat_use_different_java_charsets() {
    let mut out = Vec::new();
    Packet::Login(8, "éÇΩ".into(), "x".into(), 66)
        .write(&mut out)
        .unwrap();
    assert_eq!(&out[..6], &[0, 8, 130, 128, 234, 32]);
    assert_eq!(out[66], b'x');
    assert_eq!(&out[129..], &[32, 66]);
    let chat = Packet::Chat("a\0\u{10000}".into());
    let wire = [
        13, 0, 9, b'a', 0xc0, 0x80, 0xed, 0xa0, 0x80, 0xed, 0xb0, 0x80,
    ];
    out.clear();
    chat.write(&mut out).unwrap();
    assert_eq!(out, wire);
    assert_eq!(Packet::read(&mut &wire[..]).unwrap(), chat);
}

#[test]
fn zero_padding_is_consumed_but_not_part_of_the_compressed_stream() {
    let mut buf = vec![3, 0, 2, 31, 139];
    buf.resize(1027, 42);
    buf.extend_from_slice(&[80, 1]);
    let mut stream = &buf[..];
    assert_eq!(
        Packet::read(&mut stream).unwrap(),
        Packet::Blocks(vec![31, 139], 80)
    );
    assert_eq!(Packet::read(&mut stream).unwrap(), Packet::KeepAlive);
    assert!(Packet::read(&mut &[17, 4, 1][..]).is_err());
}

#[test]
fn level_length_is_inside_gzip_and_truncation_is_rejected() {
    let bytes = compress(&[1, 2, 3]).unwrap();
    let mut plain = Vec::new();
    flate2::read::GzDecoder::new(&bytes[..])
        .read_to_end(&mut plain)
        .unwrap();
    assert_eq!(plain, [0, 0, 0, 3, 1, 2, 3]);
    assert!(inflate(&bytes, &mut [0; 2]).is_err());
    assert!(inflate(&bytes[..bytes.len() - 1], &mut [0; 3]).is_err());
}

#[test]
fn variable_fields_keep_the_next_opcode_aligned() {
    let packets = [
        Packet::Metadata(42, vec![0, 127, 33, 127, 0, 162, 0, 1, 127, 0, 127, 127]),
        Packet::Vehicle(8, 50, IVec3::ZERO, 0, IVec3::ZERO),
        Packet::Vehicle(9, 60, IVec3::Y, 8, IVec3::new(-32768, 0, 32767)),
        Packet::Items(0, vec![Stack::default(), Stack::new(1, 64)]),
        Packet::RelativeLook(8, IVec3::new(-128, 10, 127), 255, 4),
        Packet::Explosion(Vec3::new(-2.8, 3.0, 5.5), 1.0, vec![IVec3::new(-3, 4, 0)]),
    ];
    let mut bytes = Vec::new();
    for packet in &packets {
        packet.write(&mut bytes).unwrap();
    }
    assert_eq!(&bytes[bytes.len() - 3..], &[255, 1, 251]);
    let mut stream = &bytes[..];
    for packet in packets {
        assert_eq!(Packet::read(&mut stream).unwrap(), packet);
    }
    assert!(stream.is_empty());
    assert!(Packet::Metadata(1, vec![0, 127])
        .write(&mut Vec::new())
        .is_err());
}

#[test]
fn creative_nbt_is_not_an_inventory_slot_suffix() {
    let mut stream = &[
        50, 0, 36, 0, 1, 64, 0, 0, 0, 2, 31, 139, 32, 255, 255, 255, 255, 255, 1,
    ][..];
    assert_eq!(
        Packet::read(&mut stream).unwrap(),
        Packet::Creative(36, Stack::new(1, 64))
    );
    assert_eq!(
        Packet::read(&mut stream).unwrap(),
        Packet::Slot(255, -1, Stack::default())
    );
    assert_eq!(Packet::read(&mut stream).unwrap(), Packet::KeepAlive);
}
