use serde::{Deserialize, Serialize};
use std::fmt::{self, Display};
use std::io::{Read, Write};

use base64::prelude::*;
use hickory_resolver::TokioResolver;
use hickory_resolver::config::ResolverConfig;
use hickory_resolver::name_server::TokioConnectionProvider;
use hickory_resolver::proto::ProtoErrorKind;
use hickory_resolver::{ResolveError, ResolveErrorKind};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", content = "message")]
pub enum P53Error {
    DomainNotFound(String),
    RecordNotFound(String),
    InvalidRecord(String),
    NetworkError(String),
    SystemError(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct P53Response {
    pub mime_type: Option<String>,
    pub data: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct P53EncodeOptions {
    pub compress: bool,
    pub mime_type: Option<String>,
    pub max_record_len: usize,
    pub meta_bytes: Vec<u8>,
}

impl Default for P53EncodeOptions {
    fn default() -> Self {
        Self {
            compress: true,
            mime_type: None,
            max_record_len: 2048,
            meta_bytes: Vec::new(),
        }
    }
}

#[derive(Clone)]
pub struct P53Client {
    resolver: TokioResolver,
}

struct P53Packet {
    chunk_index: u64,
    data: Vec<u8>,
}

struct P53Metadata {
    flags: u8,
    mime_type: Option<String>,
}

const PROTOCOL_VERSION: u8 = 1;
const META_HEADER_LEN: usize = 6;
const FLAG_COMPRESSED: u8 = 0x01;
const SHARD_MANIFEST_PREFIX: &str = "p53-shards:v1;";

pub fn encode_shard_manifest(count: u32) -> String {
    format!("{}count={}", SHARD_MANIFEST_PREFIX, count)
}

pub fn parse_shard_manifest(record: &[u8]) -> Result<Option<u32>, P53Error> {
    if !record.starts_with(SHARD_MANIFEST_PREFIX.as_bytes()) {
        return Ok(None);
    }

    let rest = &record[SHARD_MANIFEST_PREFIX.len()..];
    let rest_str = std::str::from_utf8(rest).map_err(|e| {
        P53Error::InvalidRecord(format!("Shard manifest is not valid UTF-8: {}", e))
    })?;

    let mut count: Option<u32> = None;
    for part in rest_str.split(';') {
        if part.is_empty() {
            continue;
        }
        let mut iter = part.splitn(2, '=');
        let key = iter.next().unwrap_or("");
        let value = iter.next().unwrap_or("");
        if key == "count" {
            count = Some(value.parse::<u32>().map_err(|e| {
                P53Error::InvalidRecord(format!("Invalid shard count in manifest: {}", e))
            })?);
        }
    }

    match count {
        Some(0) => Err(P53Error::InvalidRecord(
            "Shard manifest count must be greater than 0".to_string(),
        )),
        Some(count) => Ok(Some(count)),
        None => Err(P53Error::InvalidRecord(
            "Shard manifest missing count".to_string(),
        )),
    }
}

pub fn encode_records(data: &[u8], options: &P53EncodeOptions) -> Result<Vec<String>, P53Error> {
    if options.max_record_len == 0 {
        return Err(P53Error::InvalidRecord(
            "max_record_len must be greater than 0".to_string(),
        ));
    }

    let payload = if options.compress {
        brotli_compress(data)?
    } else {
        data.to_vec()
    };
    let flags = if options.compress { FLAG_COMPRESSED } else { 0 };

    let mime_bytes = options.mime_type.as_deref().unwrap_or("").as_bytes();
    if mime_bytes.len() > u16::MAX as usize {
        return Err(P53Error::InvalidRecord(
            "MIME type is too long (max 65535 bytes)".to_string(),
        ));
    }
    if options.meta_bytes.len() > u16::MAX as usize {
        return Err(P53Error::InvalidRecord(
            "meta_bytes is too long (max 65535 bytes)".to_string(),
        ));
    }
    let mime_len = mime_bytes.len() as u16;
    let meta_len = options.meta_bytes.len() as u16;

    let mut meta_header =
        Vec::with_capacity(META_HEADER_LEN + mime_bytes.len() + options.meta_bytes.len());

    meta_header.push(PROTOCOL_VERSION);
    meta_header.push(flags);
    meta_header.extend_from_slice(&mime_len.to_be_bytes());
    meta_header.extend_from_slice(&meta_len.to_be_bytes());
    meta_header.extend_from_slice(mime_bytes);
    meta_header.extend_from_slice(&options.meta_bytes);

    let max_packet_bytes = (options.max_record_len / 4) * 3;
    if max_packet_bytes < 8 + meta_header.len() {
        return Err(P53Error::InvalidRecord(format!(
            "max_record_len {} is too small for packet metadata",
            options.max_record_len
        )));
    }

    let max_payload_first = max_packet_bytes - 8 - meta_header.len();
    let max_payload = max_packet_bytes - 8;

    if payload.len() > 0 && max_payload_first == 0 {
        return Err(P53Error::InvalidRecord(format!(
            "max_record_len {} is too small to fit any payload bytes in the first record",
            options.max_record_len
        )));
    }

    if max_payload == 0 {
        return Err(P53Error::InvalidRecord(format!(
            "max_record_len {} is too small to fit any payload bytes",
            options.max_record_len
        )));
    }

    let mut records = Vec::new();
    let mut offset = 0usize;
    let mut index = 0u64;

    loop {
        let max_chunk = if index == 0 {
            max_payload_first
        } else {
            max_payload
        };
        let end = (offset + max_chunk).min(payload.len());
        let chunk = &payload[offset..end];

        let mut packet = Vec::with_capacity(8 + meta_header.len() + chunk.len());
        packet.extend_from_slice(&index.to_be_bytes());

        if index == 0 {
            packet.extend_from_slice(&meta_header);
        }

        packet.extend_from_slice(chunk);

        let encoded = BASE64_STANDARD.encode(packet);
        if encoded.len() > options.max_record_len {
            return Err(P53Error::InvalidRecord(format!(
                "Encoded record length {} exceeds max_record_len {}",
                encoded.len(),
                options.max_record_len
            )));
        }

        records.push(encoded);

        if end >= payload.len() {
            break;
        }

        offset = end;
        index += 1;
    }

    Ok(records)
}

impl P53Client {
    pub fn new() -> Result<Self, P53Error> {
        let resolver = TokioResolver::builder_with_config(
            ResolverConfig::cloudflare(),
            TokioConnectionProvider::default(),
        )
        .build();

        Ok(P53Client { resolver })
    }

    fn construct_addr(domain: &str, route: &str) -> String {
        if route.len() > 0 {
            format!("p53.{}.{}", route, domain)
        } else {
            format!("p53.{}", domain)
        }
    }

    fn construct_shard_addr(domain: &str, route: &str, shard: u32) -> String {
        if route.is_empty() {
            format!("p53.s{}.{}", shard, domain)
        } else {
            format!("p53.{}.s{}.{}", route, shard, domain)
        }
    }

    pub fn parse_url(url: &str) -> Result<(String, String), P53Error> {
        let url = if let Some(stripped) = url.strip_prefix("port53://") {
            stripped
        } else {
            return Err(P53Error::InvalidRecord(format!(
                "URL must start with port53://: {}",
                url
            )));
        };

        let end = url.find(|c| c == '?' || c == '#').unwrap_or(url.len());
        let url = url[..end].trim_end_matches('/');

        let parts: Vec<&str> = url.splitn(2, '/').collect();

        let domain = parts[0].to_string();
        let route = if parts.len() > 1 {
            parts[1].replace("/", ".")
        } else {
            "".to_string()
        };

        Ok((domain, route))
    }

    pub async fn request(&self, domain: &str, route: &str) -> Result<String, P53Error> {
        let response = self.request_bytes(domain, route).await?;
        let result = String::from_utf8(response.data).map_err(|e| {
            P53Error::InvalidRecord(format!(
                "UTF-8 decode error for {}: {}",
                Self::construct_addr(domain, route),
                e
            ))
        })?;
        Ok(result)
    }

    pub async fn request_bytes(&self, domain: &str, route: &str) -> Result<P53Response, P53Error> {
        let addr = Self::construct_addr(domain, route);
        let records = self.lookup_txt_records(domain, &addr).await?;

        if let Some(shard_count) = find_shard_manifest(&records)? {
            if records.len() != 1 {
                return Err(P53Error::InvalidRecord(format!(
                    "Shard manifest for {} must be the only TXT record",
                    addr
                )));
            }
            return self.request_sharded_bytes(domain, route, shard_count).await;
        }

        decode_txt_records(&addr, records)
    }

    async fn request_sharded_bytes(
        &self,
        domain: &str,
        route: &str,
        shard_count: u32,
    ) -> Result<P53Response, P53Error> {
        let mut combined = Vec::new();
        let mut mime_type: Option<String> = None;

        for shard in 0..shard_count {
            let addr = Self::construct_shard_addr(domain, route, shard);
            let records = self.lookup_txt_records(domain, &addr).await?;

            if let Some(_) = find_shard_manifest(&records)? {
                return Err(P53Error::InvalidRecord(format!(
                    "Shard record {} must not contain a shard manifest",
                    addr
                )));
            }
            let response = decode_txt_records(&addr, records)?;

            if mime_type.is_none() {
                mime_type = response.mime_type.clone();
            } else if response.mime_type != mime_type {
                return Err(P53Error::InvalidRecord(format!(
                    "Shard MIME type mismatch for {}",
                    addr
                )));
            }

            combined.extend_from_slice(&response.data);
        }

        Ok(P53Response {
            mime_type,
            data: combined,
        })
    }

    async fn lookup_txt_records(&self, domain: &str, addr: &str) -> Result<Vec<Vec<u8>>, P53Error> {
        let res = match self.resolver.txt_lookup(addr).await {
            Ok(res) => res,
            Err(err) => {
                return Err(map_resolve_error_with_domain(&self.resolver, domain, addr, err).await);
            }
        };

        let mut records = Vec::new();
        for txt in res.iter() {
            let txt_data: Vec<u8> = txt
                .txt_data()
                .iter()
                .flat_map(|b| b.iter().cloned())
                .collect();
            records.push(txt_data);
        }

        if records.is_empty() {
            return Err(P53Error::RecordNotFound(format!(
                "TXT lookup returned no records for {}",
                addr
            )));
        }

        Ok(records)
    }
}

fn find_shard_manifest(records: &[Vec<u8>]) -> Result<Option<u32>, P53Error> {
    let mut manifest: Option<u32> = None;
    for record in records {
        if let Some(count) = parse_shard_manifest(record)? {
            if manifest.is_some() {
                return Err(P53Error::InvalidRecord(
                    "Multiple shard manifests found".to_string(),
                ));
            }
            manifest = Some(count);
        }
    }
    Ok(manifest)
}

fn decode_txt_records(addr: &str, records: Vec<Vec<u8>>) -> Result<P53Response, P53Error> {
    let mut chunks = vec![];

    for record in records {
        let decoded_packet = BASE64_STANDARD.decode(record).map_err(|e| {
            P53Error::InvalidRecord(format!("Base64 decode error for {}: {}", addr, e))
        })?;

        if decoded_packet.len() < 8 {
            return Err(P53Error::InvalidRecord(format!(
                "Decoded packet too short for {}: {} bytes",
                addr,
                decoded_packet.len()
            )));
        }

        let chunk_index = u64::from_be_bytes(decoded_packet[0..8].try_into().unwrap());
        let data = decoded_packet[8..].to_vec();

        chunks.push(P53Packet { chunk_index, data });
    }

    if chunks.is_empty() {
        return Err(P53Error::RecordNotFound(format!(
            "TXT lookup returned no records for {}",
            addr
        )));
    }

    chunks.sort_by_key(|c| c.chunk_index);
    for i in 0..chunks.len() {
        if chunks[i].chunk_index as usize != i {
            return Err(P53Error::InvalidRecord(format!(
                "Missing chunk index for {}: expected {}, found {}",
                addr, i, chunks[i].chunk_index
            )));
        }
    }

    let (metadata, payload_offset) = parse_metadata(addr, &chunks[0].data)?;
    let is_stream_compressed = (metadata.flags & FLAG_COMPRESSED) != 0;

    let mut full_data = Vec::new();
    full_data.extend_from_slice(&chunks[0].data[payload_offset..]);

    for chunk in chunks.iter().skip(1) {
        full_data.extend_from_slice(&chunk.data);
    }

    let final_data = if is_stream_compressed {
        let mut d = brotli::Decompressor::new(&full_data[..], 4096);
        let mut buffer = Vec::new();

        d.read_to_end(&mut buffer).map_err(|e| {
            P53Error::InvalidRecord(format!("Brotli decompression error for {}: {}", addr, e))
        })?;

        buffer
    } else {
        full_data
    };

    Ok(P53Response {
        mime_type: metadata.mime_type,
        data: final_data,
    })
}

fn brotli_compress(data: &[u8]) -> Result<Vec<u8>, P53Error> {
    let mut output = Vec::new();
    {
        let mut writer = brotli::CompressorWriter::new(&mut output, 4096, 5, 22);
        writer
            .write_all(data)
            .map_err(|e| P53Error::SystemError(format!("Brotli compression failed: {}", e)))?;
        writer.flush().map_err(|e| {
            P53Error::SystemError(format!("Brotli compression flush failed: {}", e))
        })?;
    }
    Ok(output)
}

fn parse_metadata(addr: &str, chunk_data: &[u8]) -> Result<(P53Metadata, usize), P53Error> {
    if chunk_data.len() < META_HEADER_LEN {
        return Err(P53Error::InvalidRecord(format!(
            "Metadata header too short for {}: {} bytes",
            addr,
            chunk_data.len()
        )));
    }

    let version = chunk_data[0];
    if version != PROTOCOL_VERSION {
        return Err(P53Error::InvalidRecord(format!(
            "Unsupported protocol version for {}: {}",
            addr, version
        )));
    }

    let flags = chunk_data[1];
    let mime_len = u16::from_be_bytes([chunk_data[2], chunk_data[3]]);
    let meta_len = u16::from_be_bytes([chunk_data[4], chunk_data[5]]);
    let mime_len_usize = mime_len as usize;
    let meta_len_usize = meta_len as usize;
    let total_len = META_HEADER_LEN + mime_len_usize + meta_len_usize;

    if chunk_data.len() < total_len {
        return Err(P53Error::InvalidRecord(format!(
            "Metadata length exceeds chunk data length for {} (mime_len {}, meta_len {}, chunk {})",
            addr,
            mime_len,
            meta_len,
            chunk_data.len()
        )));
    }

    let mime_bytes = &chunk_data[META_HEADER_LEN..META_HEADER_LEN + mime_len_usize];
    let _meta_bytes = &chunk_data
        [META_HEADER_LEN + mime_len_usize..META_HEADER_LEN + mime_len_usize + meta_len_usize];

    let mime_type = if mime_bytes.is_empty() {
        None
    } else {
        Some(
            std::str::from_utf8(mime_bytes)
                .map_err(|e| {
                    P53Error::InvalidRecord(format!(
                        "Metadata MIME type is not valid UTF-8 for {}: {}",
                        addr, e
                    ))
                })?
                .to_string(),
        )
    };

    Ok((P53Metadata { flags, mime_type }, total_len))
}

async fn map_resolve_error_with_domain(
    resolver: &TokioResolver,
    domain: &str,
    addr: &str,
    err: ResolveError,
) -> P53Error {
    if err.is_nx_domain() {
        match domain_exists(resolver, domain).await {
            Ok(true) => {
                return P53Error::RecordNotFound(format!(
                    "Route not found for {} (NXDOMAIN for {})",
                    domain, addr
                ));
            }
            Ok(false) => {
                return P53Error::DomainNotFound(format!("{} (NXDOMAIN)", domain));
            }
            Err(check_err) => {
                let check_msg = check_err.to_string();
                return P53Error::NetworkError(format!(
                    "DNS lookup failed while verifying domain {}: {} (original: {})",
                    domain, check_msg, err
                ));
            }
        }
    }

    map_resolve_error(addr, err)
}

async fn domain_exists(resolver: &TokioResolver, domain: &str) -> Result<bool, ResolveError> {
    match resolver.ns_lookup(domain).await {
        Ok(_) => Ok(true),
        Err(err) => {
            if err.is_nx_domain() {
                return Ok(false);
            }
            if err.is_no_records_found() {
                return Ok(true);
            }
            match resolver.soa_lookup(domain).await {
                Ok(_) => Ok(true),
                Err(err) => {
                    if err.is_nx_domain() {
                        Ok(false)
                    } else if err.is_no_records_found() {
                        Ok(true)
                    } else {
                        Err(err)
                    }
                }
            }
        }
    }
}

fn map_resolve_error(addr: &str, err: ResolveError) -> P53Error {
    let err_msg = err.to_string();

    if err.is_nx_domain() {
        return P53Error::DomainNotFound(format!("{} (NXDOMAIN)", addr));
    }

    if err.is_no_records_found() {
        return P53Error::RecordNotFound(format!("TXT record not found for {}", addr));
    }

    if let Some(proto) = err.proto() {
        match proto.kind() {
            ProtoErrorKind::Timeout => {
                return P53Error::NetworkError(format!(
                    "DNS lookup timed out for {}: {}",
                    addr, err_msg
                ));
            }
            ProtoErrorKind::NoConnections => {
                return P53Error::NetworkError(format!(
                    "No DNS connections available for {}: {}",
                    addr, err_msg
                ));
            }
            ProtoErrorKind::Io(_) => {
                return P53Error::NetworkError(format!(
                    "DNS I/O error while querying {}: {}",
                    addr, err_msg
                ));
            }
            ProtoErrorKind::Busy => {
                return P53Error::NetworkError(format!(
                    "DNS resolver busy while querying {}: {}",
                    addr, err_msg
                ));
            }
            ProtoErrorKind::Canceled(_) => {
                return P53Error::NetworkError(format!(
                    "DNS lookup canceled for {}: {}",
                    addr, err_msg
                ));
            }
            ProtoErrorKind::RequestRefused => {
                return P53Error::NetworkError(format!(
                    "DNS request refused for {}: {}",
                    addr, err_msg
                ));
            }
            ProtoErrorKind::NoRecordsFound { .. } => {
                return P53Error::RecordNotFound(format!("TXT record not found for {}", addr));
            }
            _ => {
                return P53Error::SystemError(format!(
                    "DNS resolver error for {}: {}",
                    addr, err_msg
                ));
            }
        }
    }

    match err.kind() {
        ResolveErrorKind::Message(msg) => {
            P53Error::SystemError(format!("Resolver error for {}: {}", addr, msg))
        }
        ResolveErrorKind::Msg(msg) => {
            P53Error::SystemError(format!("Resolver error for {}: {}", addr, msg))
        }
        ResolveErrorKind::Proto(_) => {
            P53Error::SystemError(format!("Resolver error for {}: {}", addr, err_msg))
        }
        _ => P53Error::SystemError(format!("Resolver error for {}: {}", addr, err_msg)),
    }
}

impl Display for P53Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            P53Error::DomainNotFound(domain) => write!(f, "Domain not found: {}", domain),
            P53Error::RecordNotFound(record) => write!(f, "Record not found: {}", record),
            P53Error::InvalidRecord(msg) => write!(f, "Invalid record: {}", msg),
            P53Error::NetworkError(msg) => write!(f, "Network error: {}", msg),
            P53Error::SystemError(msg) => write!(f, "System error: {}", msg),
        }
    }
}
