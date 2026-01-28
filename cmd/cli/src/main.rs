use std::env;
use std::io::{self, Read, Write};
use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use clap::{ArgGroup, Parser, Subcommand};
use mime_guess::MimeGuess;
use port53::{
    P53Client, P53EncodeOptions, encode_records, encode_shard_manifest, parse_shard_manifest,
};
use reqwest::Client;
use reqwest::StatusCode;
use serde::Deserialize;
use serde::de::DeserializeOwned;

const DEFAULT_MAX_RECORD_LEN: usize = 2048;
const DEFAULT_MAX_TOTAL_LEN: usize = 8_000;
const MAX_SHARD_SWEEP: usize = 1024;
const CLOUDFLARE_API_BASE: &str = "https://api.cloudflare.com/client/v4";

#[derive(Parser)]
#[command(
    name = "port53",
    version,
    about = "Publish Port53 content to Cloudflare DNS",
    arg_required_else_help = true
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    Publish(PublishArgs),
    Delete(DeleteArgs),
    Fetch(FetchArgs),
}

#[derive(Parser)]
#[command(group(
    ArgGroup::new("input")
        .required(true)
        .args(["file", "content", "stdin"])
))]
struct PublishArgs {
    #[arg(long, value_name = "PORT53_URL", conflicts_with_all = ["domain", "route"])]
    url: Option<String>,

    #[arg(long, value_name = "DOMAIN")]
    domain: Option<String>,

    #[arg(long, value_name = "ROUTE")]
    route: Option<String>,

    #[arg(long, value_name = "ZONE")]
    zone: Option<String>,

    #[arg(long, value_name = "PATH")]
    file: Option<PathBuf>,

    #[arg(long, value_name = "STRING")]
    content: Option<String>,

    #[arg(long)]
    stdin: bool,

    #[arg(long, value_name = "TOKEN")]
    token: Option<String>,

    #[arg(long, default_value_t = 1, value_name = "TTL")]
    ttl: u32,

    #[arg(long)]
    no_compress: bool,

    #[arg(long, value_name = "MIME_TYPE")]
    mime: Option<String>,

    #[arg(long, default_value_t = DEFAULT_MAX_RECORD_LEN, value_name = "BYTES")]
    max_record_len: usize,

    #[arg(long, default_value_t = DEFAULT_MAX_TOTAL_LEN, value_name = "BYTES")]
    max_total_len: usize,

    #[arg(long)]
    dry_run: bool,

    #[arg(long)]
    append: bool,
}

#[derive(Parser)]
struct DeleteArgs {
    #[arg(long, value_name = "PORT53_URL", conflicts_with_all = ["domain", "route"])]
    url: Option<String>,

    #[arg(long, value_name = "DOMAIN")]
    domain: Option<String>,

    #[arg(long, value_name = "ROUTE")]
    route: Option<String>,

    #[arg(long, value_name = "ZONE")]
    zone: Option<String>,

    #[arg(long, value_name = "TOKEN")]
    token: Option<String>,
}

#[derive(Parser)]
#[command(group(
    ArgGroup::new("target")
        .required(true)
        .args(["url", "domain"])
))]
struct FetchArgs {
    #[arg(long, value_name = "PORT53_URL", conflicts_with_all = ["domain", "route"])]
    url: Option<String>,

    #[arg(long, value_name = "DOMAIN")]
    domain: Option<String>,

    #[arg(long, value_name = "ROUTE")]
    route: Option<String>,

    #[arg(short, long, value_name = "PATH")]
    output: Option<PathBuf>,
}

struct CloudflareResponse<T> {
    success: bool,
    errors: Vec<CloudflareError>,
    result: Option<T>,
    result_info: Option<CloudflareResultInfo>,
}

#[derive(Deserialize)]
struct CloudflareError {
    code: i64,
    message: String,
}

#[derive(Deserialize)]
struct CloudflareZone {
    id: String,
}

#[derive(Deserialize)]
struct CloudflareDnsRecord {
    id: String,
    content: Option<String>,
}

#[derive(Deserialize, Clone)]
struct CloudflareResultInfo {
    total_pages: Option<u32>,
}

#[derive(Deserialize)]
struct CloudflareResponseRaw {
    success: bool,
    #[serde(default)]
    errors: Vec<CloudflareError>,
    #[serde(default)]
    result: Option<serde_json::Value>,
    #[serde(default)]
    result_info: Option<CloudflareResultInfo>,
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();

    match cli.command {
        Commands::Publish(args) => publish(args).await,
        Commands::Delete(args) => delete(args).await,
        Commands::Fetch(args) => fetch(args).await,
    }
}

async fn publish(args: PublishArgs) -> Result<()> {
    let (domain, route) = resolve_target(
        args.url.as_deref(),
        args.domain.as_deref(),
        args.route.as_deref(),
    )?;
    let record_name = construct_addr(&domain, &route);

    let data = read_input(&args)?;
    let compress = !args.no_compress;
    let mime_type = resolve_mime(&args)?;

    let encode_options = P53EncodeOptions {
        compress,
        mime_type: Some(mime_type.clone()),
        max_record_len: args.max_record_len,
        meta_bytes: Vec::new(),
    };
    let mut records = encode_records(&data, &encode_options)
        .map_err(|e| anyhow::anyhow!("Failed to encode payload: {}", e))?;
    let mut shards: Option<Vec<Vec<String>>> = None;
    let mut shard_report: Option<Vec<ShardPlan>> = None;

    if args.max_total_len > 0 {
        let total_len = total_record_len(&records);
        if total_len > args.max_total_len {
            let encoded_shards = encode_shards(&data, &encode_options, args.max_total_len)
                .context("Failed to shard payload to fit max total length per record name")?;
            shard_report = Some(build_shard_plan(&encoded_shards, &domain, &route));
            shards = Some(encoded_shards);
            records = Vec::new();
        }
    }

    if let Some(shard_report) = &shard_report {
        eprintln!(
            "Sharding plan: base_name={}, max_total_len={}, max_record_len={}, shards={}, max_records_per_shard~={}",
            record_name,
            args.max_total_len,
            args.max_record_len,
            shard_report.len(),
            args.max_total_len / args.max_record_len
        );
        for plan in shard_report {
            eprintln!(
                "  shard {} name={} records={} total_len={}",
                plan.index, plan.name, plan.record_count, plan.total_len
            );
        }
    } else {
        let total_len = total_record_len(&records);
        eprintln!(
            "Publish plan: base_name={}, records={}, total_len={}, max_total_len={}, max_record_len={}, max_records_per_shard~={}",
            record_name,
            records.len(),
            total_len,
            args.max_total_len,
            args.max_record_len,
            args.max_total_len / args.max_record_len
        );
    }

    if args.dry_run {
        eprintln!("Record name: {}", record_name);
        eprintln!("MIME type: {}", mime_type);

        if let Some(shards) = &shards {
            eprintln!("Shards: {}", shards.len());
            println!("{}", encode_shard_manifest(shards.len() as u32));

            for (index, shard_records) in shards.iter().enumerate() {
                eprintln!(
                    "Shard {} name: {}",
                    index,
                    construct_shard_addr(&domain, &route, index)
                );
                eprintln!("Records: {}", shard_records.len());

                for record in shard_records {
                    println!("{}", record);
                }
            }
        } else {
            eprintln!("Records: {}", records.len());
            for record in records {
                println!("{}", record);
            }
        }
        return Ok(());
    }

    let token = resolve_token(args.token.as_deref())?;
    let zone_name = args.zone.as_deref().unwrap_or(&domain);

    let client = Client::builder()
        .user_agent("port53-cli")
        .build()
        .context("Failed to build HTTP client")?;

    let zone_id = get_zone_id(&client, &token, zone_name).await?;

    if !args.append {
        delete_route_records(&client, &token, &zone_id, &domain, &route).await?;
    }

    if let Some(shards) = shards {
        let mut record_count = 0usize;
        let total_records = shards
            .iter()
            .map(|shard_records| shard_records.len())
            .sum::<usize>()
            + 1;

        let mut uploaded = 0usize;
        for (index, shard_records) in shards.iter().enumerate() {
            let shard_name = construct_shard_addr(&domain, &route, index);
            for record in shard_records {
                create_txt_record(&client, &token, &zone_id, &shard_name, record, args.ttl).await?;
                uploaded += 1;
                log_progress(uploaded, total_records, &shard_name);
                record_count += 1;
            }
        }

        let manifest = encode_shard_manifest(shards.len() as u32);
        create_txt_record(&client, &token, &zone_id, &record_name, &manifest, args.ttl).await?;
        uploaded += 1;

        log_progress(uploaded, total_records, &record_name);
        finish_progress();

        println!(
            "Published {} TXT records across {} shards to {}",
            record_count,
            shards.len(),
            record_name
        );
    } else {
        let record_count = records.len();
        let mut uploaded = 0usize;
        let total_records = record_count;

        for record in &records {
            create_txt_record(&client, &token, &zone_id, &record_name, record, args.ttl).await?;
            uploaded += 1;
            log_progress(uploaded, total_records, &record_name);
        }

        finish_progress();
        println!("Published {} TXT records to {}", record_count, record_name);
    }

    Ok(())
}

async fn delete(args: DeleteArgs) -> Result<()> {
    let (domain, route) = resolve_target(
        args.url.as_deref(),
        args.domain.as_deref(),
        args.route.as_deref(),
    )?;
    let record_name = construct_addr(&domain, &route);

    let token = resolve_token(args.token.as_deref())?;
    let zone_name = args.zone.as_deref().unwrap_or(&domain);

    let client = Client::builder()
        .user_agent("port53-cli")
        .build()
        .context("Failed to build HTTP client")?;

    let zone_id = get_zone_id(&client, &token, zone_name).await?;
    let deleted = delete_route_records(&client, &token, &zone_id, &domain, &route).await?;

    if deleted == 0 {
        println!("No TXT records found for {}", record_name);
    } else {
        println!("Deleted TXT records for {}", record_name);
    }
    Ok(())
}

async fn fetch(args: FetchArgs) -> Result<()> {
    let (domain, route) = resolve_target(
        args.url.as_deref(),
        args.domain.as_deref(),
        args.route.as_deref(),
    )?;

    let client = P53Client::new().map_err(|e| anyhow::anyhow!("Failed to init resolver: {}", e))?;
    let response = client
        .request_bytes(&domain, &route)
        .await
        .map_err(|e| anyhow::anyhow!("Failed to fetch port53 payload: {}", e))?;

    if let Some(output) = args.output {
        if output.as_os_str() == std::ffi::OsStr::new("-") {
            let mut stdout = io::stdout();
            stdout
                .write_all(&response.data)
                .context("Failed to write to stdout")?;
            let _ = stdout.flush();
        } else {
            std::fs::write(&output, &response.data)
                .with_context(|| format!("Failed to write {}", output.display()))?;
        }
    } else {
        let mut stdout = io::stdout();
        stdout
            .write_all(&response.data)
            .context("Failed to write to stdout")?;
        let _ = stdout.flush();
    }

    Ok(())
}

fn resolve_target(
    url: Option<&str>,
    domain: Option<&str>,
    route: Option<&str>,
) -> Result<(String, String)> {
    if let Some(url) = url {
        let (domain, route) =
            P53Client::parse_url(url).map_err(|e| anyhow::anyhow!("Invalid URL: {}", e))?;
        return Ok((domain, route));
    }

    let domain = domain
        .map(|d| d.to_string())
        .context("--domain is required when --url is not provided")?;
    let route = route.unwrap_or("");
    Ok((domain, normalize_route(route)))
}

fn normalize_route(route: &str) -> String {
    let trimmed = route.trim_matches('/');
    if trimmed.is_empty() {
        return String::new();
    }
    let replaced = trimmed.replace('/', ".");
    replaced.trim_matches('.').to_string()
}

fn construct_addr(domain: &str, route: &str) -> String {
    if route.is_empty() {
        format!("p53.{}", domain)
    } else {
        format!("p53.{}.{}", route, domain)
    }
}

fn construct_shard_addr(domain: &str, route: &str, shard: usize) -> String {
    if route.is_empty() {
        format!("p53.s{}.{}", shard, domain)
    } else {
        format!("p53.{}.s{}.{}", route, shard, domain)
    }
}

#[derive(Debug)]
struct ShardPlan {
    index: usize,
    name: String,
    record_count: usize,
    total_len: usize,
}

fn read_input(args: &PublishArgs) -> Result<Vec<u8>> {
    if let Some(path) = &args.file {
        return std::fs::read(path).with_context(|| format!("Failed to read {}", path.display()));
    }

    if let Some(content) = &args.content {
        return Ok(content.as_bytes().to_vec());
    }

    let mut buffer = Vec::new();
    io::stdin()
        .read_to_end(&mut buffer)
        .context("Failed to read from stdin")?;

    Ok(buffer)
}

fn resolve_mime(args: &PublishArgs) -> Result<String> {
    if let Some(mime) = &args.mime {
        return Ok(mime.to_string());
    }

    if let Some(path) = &args.file {
        let guess = MimeGuess::from_path(path);
        if let Some(mime) = guess.first() {
            return Ok(mime.to_string());
        }
        return Ok("application/octet-stream".to_string());
    }

    Ok("text/plain; charset=utf-8".to_string())
}

fn resolve_token(explicit: Option<&str>) -> Result<String> {
    if let Some(token) = explicit {
        return Ok(token.to_string());
    }

    if let Ok(token) = env::var("CLOUDFLARE_API_TOKEN") {
        return Ok(token);
    }

    if let Ok(token) = env::var("CF_API_TOKEN") {
        return Ok(token);
    }

    bail!("Cloudflare API token missing. Provide --token or set CLOUDFLARE_API_TOKEN.")
}

async fn get_zone_id(client: &Client, token: &str, zone_name: &str) -> Result<String> {
    let url = format!("{}/zones", CLOUDFLARE_API_BASE);
    let response = client
        .get(url)
        .bearer_auth(token)
        .query(&[("name", zone_name)])
        .send()
        .await
        .context("Failed to query Cloudflare zones")?;

    let parsed = parse_cloudflare_response::<Vec<CloudflareZone>>(response, "zone lookup").await?;
    let status = parsed.status;
    let body = parsed.body;

    if !status.is_success() || !body.success {
        bail!(
            "Cloudflare zone lookup failed (status {}): {}",
            status,
            format_cf_errors(&body.errors, &parsed.raw)
        );
    }

    let zones = body
        .result
        .context("Cloudflare zone lookup response missing result")?;

    if zones.is_empty() {
        bail!("Zone not found: {}", zone_name);
    }

    if zones.len() > 1 {
        bail!("Multiple zones matched: {}", zone_name);
    }

    Ok(zones[0].id.clone())
}

async fn list_txt_records(
    client: &Client,
    token: &str,
    zone_id: &str,
    record_name: &str,
) -> Result<Vec<CloudflareDnsRecord>> {
    let url = format!("{}/zones/{}/dns_records", CLOUDFLARE_API_BASE, zone_id);
    let per_page = 100u32;
    let mut page = 1u32;
    let mut records = Vec::new();

    loop {
        let response = client
            .get(&url)
            .bearer_auth(token)
            .query(&[
                ("type", "TXT"),
                ("name", record_name),
                ("per_page", &per_page.to_string()),
                ("page", &page.to_string()),
            ])
            .send()
            .await
            .context("Failed to list Cloudflare DNS records")?;

        let parsed =
            parse_cloudflare_response::<Vec<CloudflareDnsRecord>>(response, "list DNS records")
                .await?;
        let status = parsed.status;
        let body = parsed.body;

        if !status.is_success() || !body.success {
            bail!(
                "Cloudflare DNS record listing failed (status {}): {}",
                status,
                format_cf_errors(&body.errors, &parsed.raw)
            );
        }

        let mut page_records = body
            .result
            .context("Cloudflare DNS record list response missing result")?;
        let page_count = page_records.len();
        records.append(&mut page_records);

        let total_pages = body.result_info.as_ref().and_then(|info| info.total_pages);
        if let Some(total_pages) = total_pages {
            if page >= total_pages {
                break;
            }
        } else if page_count < per_page as usize {
            break;
        }

        page += 1;
    }

    Ok(records)
}

async fn delete_route_records(
    client: &Client,
    token: &str,
    zone_id: &str,
    domain: &str,
    route: &str,
) -> Result<usize> {
    let record_name = construct_addr(domain, route);
    let existing = list_txt_records(client, token, zone_id, &record_name).await?;
    let mut deleted = 0usize;

    let has_base_records = !existing.is_empty();
    let shard_count = if has_base_records {
        manifest_shard_count(&existing)?
    } else {
        None
    };

    if let Some(shard_count) = shard_count {
        for shard in 0..shard_count {
            let shard_name = construct_shard_addr(domain, route, shard as usize);

            log_delete_progress((shard as usize) + 1, shard_count as usize, &shard_name);
            let shard_records = list_txt_records(client, token, zone_id, &shard_name).await?;

            for record in shard_records {
                delete_record(client, token, zone_id, &record.id).await?;
                deleted += 1;
            }
        }
        finish_progress();
    } else {
        if has_base_records {
            eprintln!(
                "No shard manifest found for {}; probing shards 0..{}",
                record_name,
                MAX_SHARD_SWEEP - 1
            );
        } else {
            eprintln!(
                "No TXT records found at {}; probing shards 0..{}",
                record_name,
                MAX_SHARD_SWEEP - 1
            );
        }
        if let Some(last_shard) = find_last_shard(client, token, zone_id, domain, route).await? {
            let total = last_shard + 1;
            for shard in 0..=last_shard {
                let shard_name = construct_shard_addr(domain, route, shard);
                log_delete_progress(shard + 1, total, &shard_name);

                let shard_records = list_txt_records(client, token, zone_id, &shard_name).await?;
                for record in shard_records {
                    delete_record(client, token, zone_id, &record.id).await?;
                    deleted += 1;
                }
            }
            finish_progress();
        } else {
            eprintln!("No shard records found for {}", record_name);
        }
    }

    for record in existing {
        delete_record(client, token, zone_id, &record.id).await?;
        deleted += 1;
    }

    Ok(deleted)
}

async fn delete_record(client: &Client, token: &str, zone_id: &str, record_id: &str) -> Result<()> {
    let url = format!(
        "{}/zones/{}/dns_records/{}",
        CLOUDFLARE_API_BASE, zone_id, record_id
    );
    let response = client
        .delete(url)
        .bearer_auth(token)
        .send()
        .await
        .context("Failed to delete Cloudflare DNS record")?;

    let parsed =
        parse_cloudflare_response::<serde_json::Value>(response, "delete DNS record").await?;
    let status = parsed.status;
    let body = parsed.body;

    if !status.is_success() || !body.success {
        bail!(
            "Cloudflare DNS record delete failed (status {}): {}",
            status,
            format_cf_errors(&body.errors, &parsed.raw)
        );
    }

    Ok(())
}

async fn create_txt_record(
    client: &Client,
    token: &str,
    zone_id: &str,
    record_name: &str,
    content: &str,
    ttl: u32,
) -> Result<()> {
    let url = format!("{}/zones/{}/dns_records", CLOUDFLARE_API_BASE, zone_id);
    let body = serde_json::json!({
        "type": "TXT",
        "name": record_name,
        "content": content,
        "ttl": ttl,
    });

    let response = client
        .post(url)
        .bearer_auth(token)
        .json(&body)
        .send()
        .await
        .context("Failed to create Cloudflare DNS record")?;

    let parsed =
        parse_cloudflare_response::<CloudflareDnsRecord>(response, "create DNS record").await?;
    let status = parsed.status;
    let body = parsed.body;

    if !status.is_success() || !body.success {
        let mut errors = format_cf_errors(&body.errors, &parsed.raw);
        if body.errors.iter().any(|e| e.code == 83011) {
            errors.push_str(" (hint: combined content length limit hit; lower --max-total-len)");
        }
        bail!(
            "Cloudflare DNS record create failed (status {}) for {} (content_len {}): {}",
            status,
            record_name,
            content.len(),
            errors
        );
    }

    Ok(())
}

struct ParsedCloudflareResponse<T> {
    status: StatusCode,
    body: CloudflareResponse<T>,
    raw: String,
}

async fn parse_cloudflare_response<T: DeserializeOwned>(
    response: reqwest::Response,
    context: &str,
) -> Result<ParsedCloudflareResponse<T>> {
    let status = response.status();
    let raw = response
        .text()
        .await
        .with_context(|| format!("Failed to read Cloudflare {} response body", context))?;

    let raw_body: CloudflareResponseRaw = serde_json::from_str(&raw).with_context(|| {
        format!(
            "Failed to parse Cloudflare {} response (status {}): {}",
            context,
            status,
            truncate(&raw)
        )
    })?;

    let result = match raw_body.result {
        Some(value) => Some(serde_json::from_value(value).with_context(|| {
            format!(
                "Failed to decode Cloudflare {} result payload (status {})",
                context, status
            )
        })?),
        None => None,
    };

    let body = CloudflareResponse {
        success: raw_body.success,
        errors: raw_body.errors,
        result,
        result_info: raw_body.result_info,
    };

    Ok(ParsedCloudflareResponse { status, body, raw })
}

fn format_cf_errors(errors: &[CloudflareError], raw: &str) -> String {
    if errors.is_empty() {
        return format!("Unknown error. Raw response: {}", truncate(raw));
    }

    let parts: Vec<String> = errors
        .iter()
        .map(|e| format!("{}: {}", e.code, e.message))
        .collect();
    parts.join(", ")
}

fn truncate(raw: &str) -> String {
    const LIMIT: usize = 400;
    if raw.len() <= LIMIT {
        raw.to_string()
    } else {
        format!("{}…", &raw[..LIMIT])
    }
}

fn total_record_len(records: &[String]) -> usize {
    records.iter().map(|r| r.len()).sum()
}

fn encode_shards(
    data: &[u8],
    options: &P53EncodeOptions,
    max_total_len: usize,
) -> Result<Vec<Vec<String>>> {
    if max_total_len == 0 {
        bail!("max_total_len must be greater than 0 for sharding");
    }
    if data.is_empty() {
        let records = encode_records(data, options)
            .map_err(|e| anyhow::anyhow!("Failed to encode payload: {}", e))?;
        return Ok(vec![records]);
    }

    let mut shards = Vec::new();
    let mut offset = 0usize;
    while offset < data.len() {
        let remaining = data.len() - offset;
        let mut low = 1usize;
        let mut high = remaining;
        let mut best_records: Option<Vec<String>> = None;
        let mut best_len = 0usize;

        while low <= high {
            let mid = (low + high) / 2;
            let candidate = encode_records(&data[offset..offset + mid], options)
                .map_err(|e| anyhow::anyhow!("Failed to encode payload: {}", e))?;
            let total_len = total_record_len(&candidate);

            if total_len <= max_total_len {
                best_len = mid;
                best_records = Some(candidate);
                low = mid + 1;
            } else {
                if mid == 1 {
                    break;
                }
                high = mid - 1;
            }
        }

        let records = best_records.ok_or_else(|| {
            anyhow::anyhow!(
                "max_total_len {} is too small to fit any records",
                max_total_len
            )
        })?;
        shards.push(records);
        offset += best_len;
    }

    Ok(shards)
}

fn manifest_shard_count(records: &[CloudflareDnsRecord]) -> Result<Option<u32>> {
    let mut found: Option<u32> = None;
    for record in records {
        let Some(content) = record.content.as_deref() else {
            continue;
        };

        if let Some(count) = parse_shard_manifest(content.as_bytes())
            .map_err(|e| anyhow::anyhow!("Invalid shard manifest: {}", e))?
        {
            if found.is_some() {
                bail!("Multiple shard manifests found for the same record name");
            }
            found = Some(count);
        }
    }
    Ok(found)
}

fn build_shard_plan(shards: &[Vec<String>], domain: &str, route: &str) -> Vec<ShardPlan> {
    shards
        .iter()
        .enumerate()
        .map(|(index, records)| ShardPlan {
            index,
            name: construct_shard_addr(domain, route, index),
            record_count: records.len(),
            total_len: total_record_len(records),
        })
        .collect()
}

async fn find_last_shard(
    client: &Client,
    token: &str,
    zone_id: &str,
    domain: &str,
    route: &str,
) -> Result<Option<usize>> {
    if !shard_exists(client, token, zone_id, domain, route, 0).await? {
        return Ok(None);
    }

    let mut low = 0usize;
    let mut high = MAX_SHARD_SWEEP.saturating_sub(1);
    let mut last = 0usize;

    while low <= high {
        let mid = (low + high) / 2;
        if shard_exists(client, token, zone_id, domain, route, mid).await? {
            last = mid;
            low = mid + 1;
        } else if mid == 0 {
            break;
        } else {
            high = mid - 1;
        }
    }

    Ok(Some(last))
}

async fn shard_exists(
    client: &Client,
    token: &str,
    zone_id: &str,
    domain: &str,
    route: &str,
    shard: usize,
) -> Result<bool> {
    let shard_name = construct_shard_addr(domain, route, shard);
    let shard_records = list_txt_records(client, token, zone_id, &shard_name).await?;
    Ok(!shard_records.is_empty())
}

fn log_progress_base(action: &'static str, current: usize, total: usize, label: &str) {
    if total == 0 {
        return;
    }
    let percent = (current as f64 / total as f64) * 100.0;
    eprint!(
        "\r{} {}/{} ({:.0}%) {}",
        action, current, total, percent, label
    );
    let _ = io::stderr().flush();
}

fn log_delete_progress(current: usize, total: usize, label: &str) {
    log_progress_base("Deleting", current, total, label);
}

fn log_progress(current: usize, total: usize, label: &str) {
    log_progress_base("Uploading", current, total, label);
}

fn finish_progress() {
    eprintln!();
}
