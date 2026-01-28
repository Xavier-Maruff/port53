# Port53 Protocol

Version 1.0

Port53 is defined over the substrate DNS protocol, specifically over TXT records. Due to inherent limits of both the size and kind of data that (1) is accepted as part of the DNS standard and (2) is actually permitted by DNS providers, Port53 involes multiple steps of compressing, encoding, and sharding data.

Port53 doesn't enforce any specific MIME type, instead a MIME type can be set in the entry metadata, as explained later on. All data is eventually base64 encoded as the final step before writing to the DNS, to guarantee compatibility.

## URL Format and Addressing

Any Port53-scheme URL is converted to a Port53 base address where the client will first look for TXT records.
If the URL has no route, then the base address is defined as `p53.<domain>`. Otherwise, the base address includes full route, with route segments separated by periods: `p53.<route1>.<route2>.<domain>`.

For example, `port53://example.com/route` would be resolved to `p53.route.example.com`.

## Sharding & Chunking

Data sharding occurs at two levels in Port53, referred to as 'sharding' and 'chunking' respectively. The former is used when a DNS provider places limits on the number of TXT records that can be associated with a given subdomain, and involves introducing additional subdomains, and the latter is used due to limits on individual TXT record sizes, and operates on a single subdomain dividing the data amongst multiple TXT records.

## Chunking

For a given subdomain, we can define N TXT records, each with a max length L. The chunking algorithm breaks an entry of length L' into ~L'/L record packets of length L, such that when retrieved, the packets after decoding can be simply concatenated in order to reconstruct the initial entry. The packet structure is as follows:

### Packet Layout

Packets are of the following layout:

- Bytes 0..8: the packet index in the chunk (u64, big-endian)
- Bytes 8..: packet data

There is a special case if the first 8 bytes are equal to 0, i.e. the first chunk, in which the immediate data following the chunk index is the chunk metadata, defined as the following:

- Byte 0: protocol version (u8)
- Byte 1: flags (u8)
- Bytes 2..4: MIME type length (u16, big-endian)
- Bytes 4..6: additional metadata length (u16, big-endian)
- Bytes 6..(6 + mime len): MIME type string
- Bytes (6 + mime len)..(6 + mime len + meta len): Additional metadata

Currently there is only one flag bit that is defined:

- 0x01: Full stream has been Brotli compressed, requires decompression after decoding

A MIME type length of 0 is interpreted as unknown MIME type, and the client defaults to 'application/octet-stream'.

## Sharding

Sharding splits the full entry across multiple subdomains. Each shard is a complete Port53 entry, and can be independently recovered. When sharding is used, there is exactly one base TXT record, containing the shard manifest, which is plaintext UTF-8 of the format:
`p53-shards:v1;count=<N>`
where `<N>` is the number of shards.
When sharding is used, the shard subdomains are addressed by their contiguous shard index `0..N-1` immediately before the domain, i.e. `p53.<route>.s<index>.<domain>`. Like chunks, after decoding, shards are simply concatenated in order.
