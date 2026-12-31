use super::*;

#[test]
fn desktop_bundle_round_trips_and_enforces_integrity_and_size_cap() {
    let entries: Vec<(&str, &[u8])> = vec![
        ("main", b"page=2;draft=hello"),
        ("empty", b""),
        ("inspector", &[0, 1, 2, 255]),
    ];
    let encoded = encode_desktop_bundle(&entries).expect("valid bundle encodes");
    let decoded = decode_desktop_bundle(&encoded).expect("valid bundle decodes");
    assert_eq!(
        decoded,
        vec![
            ("main".to_owned(), b"page=2;draft=hello".to_vec()),
            ("empty".to_owned(), Vec::new()),
            ("inspector".to_owned(), vec![0, 1, 2, 255]),
        ]
    );

    // Exact 3 MiB raw payload succeeds.
    let exact = vec![0xA5u8; MAX_RAW_BYTES];
    let encoded_exact = encode_desktop_bundle(&[("main", &exact)]).expect("exact cap encodes");
    assert!(encoded_exact.len() <= DESKTOP_MAX_FILE_BYTES);
    let decoded_exact = decode_desktop_bundle(&encoded_exact).expect("exact cap decodes");
    assert_eq!(decoded_exact.len(), 1);
    assert_eq!(decoded_exact[0].1.len(), MAX_RAW_BYTES);

    // 1 byte over 3 MiB raw payload is rejected.
    let over = vec![0xA5u8; MAX_RAW_BYTES + 1];
    assert!(encode_desktop_bundle(&[("main", &over)]).is_none());

    // Empty entries list or empty key is rejected.
    assert!(encode_desktop_bundle(&[]).is_none());
    assert!(encode_desktop_bundle(&[("", b"x")]).is_none());

    // Tampered payload, bad magic, or trailing bytes fail decoding.
    let mut bad_magic = encoded.clone();
    bad_magic[0] ^= 0x01;
    assert!(decode_desktop_bundle(&bad_magic).is_none());

    let mut bad_hash = encoded.clone();
    let last = bad_hash.len() - 1;
    bad_hash[last] ^= 0x80;
    assert!(decode_desktop_bundle(&bad_hash).is_none());

    let mut with_trailing = encoded;
    with_trailing.push(0);
    assert!(decode_desktop_bundle(&with_trailing).is_none());
}

#[test]
fn rune_dev_script_sets_dev_state_env_and_requests_save_before_stopping() {
    let script = include_str!("../../../../scripts/rune-dev");
    assert!(
        script.contains(STATE_FILE_ENV),
        "scripts/rune-dev must export {STATE_FILE_ENV}"
    );
    assert!(
        script.contains(STATE_CONTROL_ENV),
        "scripts/rune-dev must export {STATE_CONTROL_ENV}"
    );
    let save_pos = script
        .find("handoff.request_save()")
        .expect("scripts/rune-dev must call handoff.request_save() before stopping on restart");
    let stop_pos = script[save_pos..]
        .find("stop(process)")
        .expect("scripts/rune-dev must call stop(process) after handoff.request_save()");
    assert!(stop_pos > 0);
}
