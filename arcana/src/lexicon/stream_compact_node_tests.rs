use super::binary_v2_reader::SpanRef;
use super::binary_v2_stream::NodeRef;
use super::identity::LexiconIdentity;
use super::stream_compact_node::signature_digest;

fn test_span(path: &str) -> SpanRef<'_> {
    SpanRef {
        path,
        start_line: 10,
        start_column: 20,
        end_line: 30,
        end_column: 40,
    }
}

#[test]
fn signature_digest_covers_all_duplicate_semantics() {
    let node = NodeRef {
        attributes: Some(b"{\"x\":1}"),
        content_id: Some(LexiconIdentity::from_digest([3; 32])),
        id: LexiconIdentity::from_digest([9; 32]),
        kind: "function",
        name: "name",
        owner: Some("src/file.rs"),
        path: "src/file.rs",
        qualified_name: "module::name",
        span: Some(test_span("src/file.rs")),
    };
    let base = signature_digest(&node);
    for changed in [
        NodeRef {
            attributes: Some(b"{\"x\":2}"),
            ..node
        },
        NodeRef {
            content_id: Some(LexiconIdentity::from_digest([4; 32])),
            ..node
        },
        NodeRef {
            kind: "method",
            ..node
        },
        NodeRef {
            name: "other",
            ..node
        },
        NodeRef {
            owner: Some("src/other.rs"),
            ..node
        },
        NodeRef {
            path: "src/other.rs",
            ..node
        },
        NodeRef {
            qualified_name: "module::other",
            ..node
        },
        NodeRef { span: None, ..node },
    ] {
        assert_ne!(base, signature_digest(&changed));
    }

    for span in [
        SpanRef {
            path: "src/other.rs",
            ..test_span("src/file.rs")
        },
        SpanRef {
            start_line: 11,
            ..test_span("src/file.rs")
        },
        SpanRef {
            start_column: 21,
            ..test_span("src/file.rs")
        },
        SpanRef {
            end_line: 31,
            ..test_span("src/file.rs")
        },
        SpanRef {
            end_column: 41,
            ..test_span("src/file.rs")
        },
    ] {
        assert_ne!(
            base,
            signature_digest(&NodeRef {
                span: Some(span),
                ..node
            })
        );
    }
}

#[test]
fn signature_digest_frames_optional_and_adjacent_bytes_unambiguously() {
    let node = NodeRef {
        attributes: None,
        content_id: None,
        id: LexiconIdentity::from_digest([9; 32]),
        kind: "ab",
        name: "c",
        owner: None,
        path: "d",
        qualified_name: "e",
        span: None,
    };
    let absent = signature_digest(&node);
    for changed in [
        NodeRef {
            attributes: Some(b""),
            ..node
        },
        NodeRef {
            kind: "a",
            name: "bc",
            ..node
        },
        NodeRef {
            owner: Some(""),
            ..node
        },
    ] {
        assert_ne!(absent, signature_digest(&changed));
    }
    assert_eq!(absent, signature_digest(&node));
}
