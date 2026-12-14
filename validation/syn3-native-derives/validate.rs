#[cfg(test)]
mod tests {
    use prost::Message as _;
    use zerocopy::{FromBytes, IntoBytes, Immutable, KnownLayout, TryFromBytes};

    #[derive(Clone, PartialEq, prost::Message)]
    struct Packet {
        #[prost(uint32, tag = "1")]
        id: u32,
        #[prost(enumeration = "Kind", tag = "2")]
        kind: i32,
        #[prost(oneof = "Payload", tags = "3, 4")]
        payload: Option<Payload>,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq, prost::Enumeration)]
    #[repr(i32)]
    enum Kind { Unknown = 0, Data = 7 }

    #[derive(Clone, PartialEq, prost::Oneof)]
    enum Payload {
        #[prost(string, tag = "3")]
        Text(String),
        #[prost(bytes, tag = "4")]
        Bytes(Vec<u8>),
    }

    #[derive(Debug, PartialEq, Eq, num_enum::IntoPrimitive, num_enum::TryFromPrimitive)]
    #[repr(u8)]
    enum Opcode {
        #[num_enum(alternatives = [2])]
        Start = 1,
        End = 9,
    }

    #[derive(FromBytes, IntoBytes, KnownLayout, Immutable)]
    #[repr(C)]
    struct Header { magic: [u8; 2], length: [u8; 2] }

    #[derive(Debug, PartialEq, Eq, TryFromBytes, KnownLayout, Immutable)]
    #[repr(u8)]
    enum Flag { Off = 0, On = 1 }

    #[test]
    fn protobuf_wire_contract() {
        let packet = Packet { id: 150, kind: Kind::Data.into(), payload: Some(Payload::Text("x".into())) };
        let encoded = packet.encode_to_vec();
        assert_eq!(encoded, [8, 150, 1, 16, 7, 26, 1, b'x']);
        assert_eq!(Packet::decode(&encoded[..]).unwrap(), packet);
        assert!(Kind::try_from(9).is_err());
    }

    #[test]
    fn discriminants_and_aliases() {
        assert_eq!(Opcode::try_from(2), Ok(Opcode::Start));
        assert_eq!(u8::from(Opcode::End), 9);
        assert!(Opcode::try_from(3).is_err());
    }

    #[test]
    fn binary_layout_and_invalid_enum() {
        let bytes = [b'A', b'B', 0x34, 0x12];
        let header = Header::ref_from_bytes(&bytes).unwrap();
        assert_eq!(header.magic, *b"AB");
        assert_eq!(u16::from_le_bytes(header.length), 0x1234);
        assert_eq!(header.as_bytes(), bytes);
        assert_eq!(*Flag::try_ref_from_bytes(&[1]).unwrap(), Flag::On);
        assert!(Flag::try_ref_from_bytes(&[2]).is_err());
    }
}
