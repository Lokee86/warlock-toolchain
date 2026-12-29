use super::common::{
    NODE_KINDS, decode_attributes, optional, read_code, read_factored, read_qname,
};
use super::reader::{Reader, binary_error};
use super::v2_fields::{identity, string_table};
use super::{MAGIC_V2, MAX_EXTERNAL_REFERENCES, MAX_RECORDS, MAX_SECTION_SIZE, MAX_STRING_SIZE};
use crate::{FactObject, FactRecord, NodeRecord, StorageError};

pub(crate) struct Parts<'a> {
    pub(crate) object: FactObject,
    strings: Vec<String>,
    external: Vec<String>,
    nodes: &'a [u8],
    edges: &'a [u8],
    unresolved: &'a [u8],
}

pub(crate) fn decode(bytes: &[u8]) -> Result<FactObject, StorageError> {
    let mut parts = parts(bytes)?;
    let mut records = Vec::new();
    let ids = parts.visit_nodes(|node| {
        records.push(FactRecord::Node(node));
        Ok::<_, StorageError>(())
    })?;
    parts.visit_relations(&ids, &mut |record| {
        records.push(record);
        Ok::<_, StorageError>(())
    })?;
    parts.object.records = records;
    Ok(parts.object)
}

pub(crate) fn decode_nodes_only(
    bytes: &[u8],
) -> Result<(FactObject, Vec<NodeRecord>), StorageError> {
    let parts = parts(bytes)?;
    let mut nodes = Vec::new();
    decode_nodes(parts.nodes, &parts.strings, &parts.object.owner, |node| {
        nodes.push(node);
        Ok::<_, StorageError>(())
    })?;
    Ok((parts.object, nodes))
}

pub(crate) fn parts(bytes: &[u8]) -> Result<Parts<'_>, StorageError> {
    if !bytes.starts_with(MAGIC_V2) {
        return Err(binary_error("invalid v2 object magic"));
    }
    let mut reader = Reader::at(bytes, MAGIC_V2.len());
    let version = reader.uvarint("object version")?;
    let schema_version = reader.uvarint("schema version")?;
    let strings = string_table(&mut reader)?;
    let language = reader.string_ref(&strings, "language")?.to_owned();
    let owner = reader.string_ref(&strings, "owner")?.to_owned();
    let source_content_id = identity(&mut reader, &strings, "source content ID")?;
    let adapter_version = reader.string_ref(&strings, "adapter version")?.to_owned();
    let analysis_config_id = identity(&mut reader, &strings, "analysis config ID")?;

    let external = external_references(&mut reader, &strings)?;
    let nodes = reader.bytes("node section", MAX_SECTION_SIZE)?;
    let edges = reader.bytes("edge section", MAX_SECTION_SIZE)?;
    let unresolved = reader.bytes("unresolved section", MAX_SECTION_SIZE)?;
    reader.finish("fact object")?;

    Ok(Parts {
        object: FactObject {
            version,
            language,
            owner,
            source_content_id,
            adapter_version,
            schema_version,
            analysis_config_id,
            records: Vec::new(),
        },
        strings,
        external,
        nodes,
        edges,
        unresolved,
    })
}

fn external_references(
    reader: &mut Reader<'_>,
    strings: &[String],
) -> Result<Vec<String>, StorageError> {
    let count = reader.count("external references", MAX_EXTERNAL_REFERENCES)?;
    let mut external = Vec::with_capacity(count);
    for _ in 0..count {
        external.push(identity(reader, strings, "external reference")?);
    }
    Ok(external)
}

fn decode_nodes<E: From<StorageError>>(
    bytes: &[u8],
    strings: &[String],
    object_owner: &str,
    mut visit: impl FnMut(NodeRecord) -> Result<(), E>,
) -> Result<(), E> {
    let mut reader = Reader::new(bytes);
    let count = reader.count("node records", MAX_RECORDS)?;
    for _ in 0..count {
        let attributes = decode_attributes(reader.bytes("record attributes", MAX_STRING_SIZE)?)?;
        let content_id = optional(identity(&mut reader, strings, "node content ID")?);
        let id = identity(&mut reader, strings, "node ID")?;
        let kind = read_code(&mut reader, strings, NODE_KINDS, "node kind")?;
        let name = reader.string_ref(strings, "node name")?.to_owned();
        let owner = optional(read_factored(
            &mut reader,
            strings,
            object_owner,
            "node owner",
        )?);
        let path = read_factored(&mut reader, strings, object_owner, "node path")?;
        let qualified_name = read_qname(
            &mut reader,
            strings,
            &name,
            &path,
            object_owner,
            "node qualified name",
        )?;
        let span = reader.span(strings)?;
        visit(NodeRecord {
            attributes,
            content_id,
            id,
            kind,
            name,
            owner,
            path,
            qualified_name,
            span,
        })?;
    }
    reader.finish("node section")?;
    Ok(())
}

impl Parts<'_> {
    pub(crate) fn counts(&self) -> Result<[usize; 3], StorageError> {
        let count = |bytes: &[u8]| Reader::new(bytes).count("record", MAX_RECORDS);
        Ok([
            count(self.nodes)?,
            count(self.edges)?,
            count(self.unresolved)?,
        ])
    }

    pub(crate) fn visit_nodes<E: From<StorageError>>(
        &self,
        mut visit: impl FnMut(NodeRecord) -> Result<(), E>,
    ) -> Result<Vec<String>, E> {
        let mut ids = Vec::new();
        decode_nodes(self.nodes, &self.strings, &self.object.owner, |node| {
            ids.push(node.id.clone());
            visit(node)
        })?;
        Ok(ids)
    }

    pub(crate) fn nodes<E: From<StorageError>>(
        &self,
        visit: impl FnMut(NodeRecord) -> Result<(), E>,
    ) -> Result<(), E> {
        decode_nodes(self.nodes, &self.strings, &self.object.owner, visit)
    }

    pub(crate) fn visit_relations<E: From<StorageError>>(
        &self,
        ids: &[String],
        visit: &mut impl FnMut(FactRecord) -> Result<(), E>,
    ) -> Result<(), E> {
        super::v2_records::visit_edges(
            self.edges,
            &self.strings,
            &self.external,
            ids,
            &self.object.owner,
            visit,
        )?;
        super::v2_records::visit_unresolved(
            self.unresolved,
            &self.strings,
            &self.external,
            ids,
            &self.object.owner,
            visit,
        )
    }
}

#[cfg(test)]
mod tests {
    use crate::{EdgeRecord, FactObject, FactRecord, NodeRecord};

    use super::{decode, decode_nodes_only, parts};
    #[test]
    fn nodes_only_decode_skips_relationship_payloads() {
        let object = FactObject {
            version: 1,
            language: "python".into(),
            owner: "a.py".into(),
            source_content_id: String::new(),
            adapter_version: "test".into(),
            schema_version: 1,
            analysis_config_id: "config".into(),
            records: vec![
                FactRecord::Node(NodeRecord {
                    attributes: None,
                    content_id: None,
                    id: "node:a".into(),
                    kind: "function".into(),
                    name: "run".into(),
                    owner: Some("a.py".into()),
                    path: "a.py".into(),
                    qualified_name: "a.run".into(),
                    span: None,
                }),
                FactRecord::Edge(EdgeRecord {
                    attributes: None,
                    owner: Some("a.py".into()),
                    relation: "calls".into(),
                    source: "node:a".into(),
                    span: None,
                    target: "node:a".into(),
                }),
            ],
        };
        let mut encoded = super::super::v2_write::encode(&object).expect("encode object");
        let edge_start = {
            let parsed = parts(&encoded).expect("split object");
            assert_eq!(parsed.edges.first().copied(), Some(1));
            parsed.edges.as_ptr() as usize - encoded.as_ptr() as usize
        };

        encoded[edge_start] = 2;
        assert!(decode(&encoded).is_err());
        let (_, nodes) = decode_nodes_only(&encoded).expect("decode nodes only");
        assert_eq!(nodes.len(), 1);
        assert_eq!(nodes[0].id, "node:a");
    }
}
