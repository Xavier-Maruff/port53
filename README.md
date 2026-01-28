# Port53

Port53 is an attempt to use the DNS as a terrible but wildly fast CDN. This repo contains:

- The core Port53 protocol implementation
- The Port53 browser, with which you can load P53-hosted sites and media
- A CLI that simplifies Port53 CRUD

# The protocol

Port53 is built on DNS TXT records, and involves a series of data sharding and encoding operations to spread data out over subdomains and ensure that we produce valid DNS records that will be accepted by the provider.
To read more about the protocol specifics, check out [PROTOCOL.md](/PROTOCOL.md).

# The browser

The Port53 browser is insanely minimal, built on Tauri. It integrates the Port53 protocol natively (and nothing else), so you can navigate to sites like `port53://welltyped.systems/port53` (which hosts a Port53 spec). No releases yet, so to generate the binary, clone this repo and run:

```sh
bun install # or npm, etc.
bun tauri build
```

## The CLI

Set your Cloudflare API token in the env as `CLOUDFLARE_API_TOKEN`, and then you're set to use the CLI to manage what you host with Port53. No releases yet, if you want to use the CLI just clone this repo and run `cargo run -p port53-cli -- --help` to get started.
