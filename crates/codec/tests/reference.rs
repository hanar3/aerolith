use aerolith_codec::{
    ARCHIVE_SCHEMA_ID, CodecError, HEADER_LENGTH, Message, TEMPLATES, encode, frame, template,
};

const JAVA: &str = include_str!("fixtures/java.tsv");
const C: &str = include_str!("fixtures/c.tsv");

fn unhex(hex: &str) -> Vec<u8> {
    hex.as_bytes()
        .chunks_exact(2)
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect()
}

fn assert_vectors(vectors: &str) {
    for line in vectors.lines() {
        let [schema, id, fields, hex]: [&str; 4] =
            line.split('\t').collect::<Vec<_>>().try_into().unwrap();
        let template = template(schema.parse().unwrap(), id.parse().unwrap()).unwrap();
        let fixed: Vec<i64> = fields
            .split(',')
            .map(|value| value.parse().unwrap())
            .collect();
        let variable: Vec<_> = (0..template.variable.len())
            .map(|index| [b'a' + index as u8, b'!', b'~'])
            .collect();
        let variable: Vec<&[u8]> = variable.iter().map(|bytes| bytes.as_slice()).collect();
        let reference = unhex(hex);

        let message = Message::decode(&reference).unwrap();
        for (index, &value) in fixed.iter().enumerate() {
            assert_eq!(message.fixed(index), Some(value), "{}", template.name);
        }
        assert!(message.variable().eq(variable.iter().copied().map(Some)));

        let mut output = vec![0xff; reference.len() + 1];
        let length = encode(&mut output, template, &fixed, &variable).unwrap();
        assert_eq!(length, reference.len());
        assert_eq!(&output[..length], reference, "{}", template.name);
        assert_eq!(output[length], 0xff);

        // Every proper prefix of a current-version vector must fail.
        for length in 0..reference.len() {
            assert!(
                Message::decode(&reference[..length]).is_err(),
                "{} prefix {length}",
                template.name
            );
        }
    }
}

#[test]
fn java_reference_covers_both_schemas() {
    assert_eq!(JAVA.lines().count(), TEMPLATES.len());
    assert_vectors(JAVA);
}

#[test]
fn c_reference_matches_archive_vectors() {
    assert_vectors(C);
    for line in C.lines() {
        assert!(JAVA.lines().any(|java| java == line));
    }
}

#[test]
fn older_control_response_uses_acting_block_and_schema_null() {
    let current = unhex(JAVA.lines().next().unwrap().split('\t').nth(3).unwrap());
    let mut older = current;
    older[0..2].copy_from_slice(&28u16.to_le_bytes());
    older[6..8].copy_from_slice(&3u16.to_le_bytes());
    older.drain(HEADER_LENGTH + 28..HEADER_LENGTH + 32);
    let message = Message::decode(&older).unwrap();
    assert_eq!(message.fixed(4), Some(0));
    assert_eq!(message.variable().next(), Some(Some(b"a!~".as_slice())));

    older[6..8].copy_from_slice(&4u16.to_le_bytes());
    assert_eq!(
        Message::decode(&older).unwrap_err(),
        CodecError::InvalidBlockLength
    );
}

#[test]
fn variable_length_and_output_capacity_are_checked() {
    let descriptor = template(ARCHIVE_SCHEMA_ID, 4).unwrap();
    let mut output = [0x5a; 31];
    assert_eq!(
        encode(&mut output, descriptor, &[1, 2, 3, 0], &[b"aeron:ipc"]),
        Err(CodecError::Truncated)
    );
    assert_eq!(output, [0x5a; 31]);

    let mut output = [0; 64];
    let length = encode(&mut output, descriptor, &[1, 2, 3, 0], &[b"aeron:ipc"]).unwrap();
    let var_offset = HEADER_LENGTH + usize::from(descriptor.block_length);
    output[var_offset..var_offset + 4].copy_from_slice(&u32::MAX.to_le_bytes());
    assert_eq!(
        Message::decode(&output[..length]).unwrap_err(),
        CodecError::VariableFieldTooLong
    );
}

#[test]
fn segment_base_contains_position_for_power_of_two_geometries() {
    for term_shift in 16..=22 {
        for segment_shift in term_shift..=30 {
            let term = 1u32 << term_shift;
            let segment = 1u32 << segment_shift;
            for start in [0, 64, i64::from(term) + 256, i64::MAX - i64::from(segment)] {
                for delta in [0, 32, i64::from(segment) - 32, i64::from(segment)] {
                    let position = start + delta;
                    let base =
                        frame::segment_base_position(start, position, term, segment).unwrap();
                    assert!(base <= position && position - base < i64::from(segment));
                    assert_eq!(base % i64::from(term), 0);
                    assert_eq!(
                        (base - start + start % i64::from(term)) % i64::from(segment),
                        0
                    );
                }
            }
        }
    }
    assert_eq!(
        frame::segment_base_position(64, 32, 65_536, 65_536),
        Err(frame::FrameError::InvalidPosition)
    );
    assert_eq!(
        frame::segment_base_position(0, 0, 24, 48),
        Err(frame::FrameError::InvalidGeometry)
    );
}

#[test]
fn auth_connect_before_client_info_keeps_credentials_and_absent_field() {
    let vector = C.lines().next().unwrap().split('\t').nth(3).unwrap();
    let mut older = unhex(vector);
    older[6..8].copy_from_slice(&11u16.to_le_bytes());
    older.truncate(older.len() - 7);
    let message = Message::decode(&older).unwrap();
    assert_eq!(message.header().version, 11);
    assert!(
        message
            .variable()
            .eq([Some(b"a!~".as_slice()), Some(b"b!~".as_slice()), None])
    );

    // A future fixed field shifts the start of the variable fields.
    older[0..2].copy_from_slice(&20u16.to_le_bytes());
    older[6..8].copy_from_slice(&15u16.to_le_bytes());
    older.splice(HEADER_LENGTH + 16..HEADER_LENGTH + 16, [0x99; 4]);
    older.extend_from_slice(&[3, 0, 0, 0, b'c', b'!', b'~']);
    older.extend_from_slice(&[2, 0, 0, 0, b'x', b'y']);
    let future = Message::decode(&older).unwrap();
    assert!(future.variable().eq([
        Some(b"a!~".as_slice()),
        Some(b"b!~".as_slice()),
        Some(b"c!~".as_slice())
    ]));
}
