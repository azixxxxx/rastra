//! `bp-catalog` CLI: offline catalog verification and disk cache status/gc.

use std::path::PathBuf;
use std::process::ExitCode;

use bp_catalog::cache::{format_status, unix_now};
use bp_catalog::{builtin_index, policy_summary, CacheConfig, DiskCache, Index, VERSION};

const USAGE: &str = "bp-catalog <command>

Commands:
  verify [index.json]                  Verify catalog/v1/index.json schema + canonical digest
  builtin                              Verify and summarize the bundled offline catalog
  status --root <dir> [--quota-mib N]  Show LRU cache status (quota 512..20480 MiB)
  gc --root <dir> [--quota-mib N]      Evict unpinned LRU entries to quota and remove orphans
  policy                               Print license, exclusion, and cache policy summary
  version                              Print version";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(msg) => {
            eprintln!("error: {msg}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: &[String]) -> Result<(), String> {
    let Some(cmd) = args.first().map(String::as_str) else {
        println!("{USAGE}");
        return Ok(());
    };
    match cmd {
        "verify" => cmd_verify(&args[1..]),
        "builtin" => cmd_builtin(),
        "status" => cmd_cache("status", &args[1..]),
        "gc" => cmd_cache("gc", &args[1..]),
        "policy" => {
            println!("{}", policy_summary());
            Ok(())
        }
        "version" | "--version" | "-V" => {
            println!("bp-catalog {VERSION}");
            Ok(())
        }
        "help" | "--help" | "-h" => {
            println!("{USAGE}");
            Ok(())
        }
        other => Err(format!("unknown command '{other}'\n{USAGE}")),
    }
}

fn print_summary(index: &Index) -> Result<(), String> {
    let summary = index.verify(None).map_err(|e| e.to_string())?;
    let collections: Vec<String> = summary
        .collections
        .iter()
        .map(|(name, count)| format!("{name}={count}"))
        .collect();
    println!(
        "OK schema={} revision={} entries={} digest={} collections={}",
        index.schema,
        index.revision,
        summary.entries,
        summary.digest,
        collections.join(",")
    );
    Ok(())
}

fn cmd_verify(args: &[String]) -> Result<(), String> {
    use std::io::Read as _;
    let path = args.first().map(PathBuf::from).unwrap_or_else(|| PathBuf::from("catalog/v1/index.json"));
    let cap = bp_catalog::json::MAX_JSON_BYTES as u64;
    let file = std::fs::File::open(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let meta = file.metadata().map_err(|e| format!("{}: {e}", path.display()))?;
    if !meta.file_type().is_file() {
        return Err(format!("{}: not a regular file", path.display()));
    }
    if meta.len() > cap {
        return Err(format!("{}: exceeds 4 MiB manifest cap", path.display()));
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    file.take(cap + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    if bytes.len() as u64 > cap {
        return Err(format!("{}: exceeds 4 MiB manifest cap", path.display()));
    }
    let index = Index::parse(&bytes).map_err(|e| e.to_string())?;
    print_summary(&index)
}

fn cmd_builtin() -> Result<(), String> {
    let index = builtin_index().map_err(|e| e.to_string())?;
    print_summary(&index)
}

fn parse_cache_args(args: &[String]) -> Result<(PathBuf, Option<u64>), String> {
    let mut root: Option<PathBuf> = None;
    let mut quota_mib: Option<u64> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--root" => {
                i += 1;
                let value = args.get(i).ok_or("--root requires a directory")?;
                root = Some(PathBuf::from(value));
            }
            "--quota-mib" => {
                i += 1;
                let value = args.get(i).ok_or("--quota-mib requires a number")?;
                let parsed: u64 = value.parse().map_err(|_| format!("invalid --quota-mib '{value}'"))?;
                quota_mib = Some(parsed);
            }
            other => return Err(format!("unknown argument '{other}'")),
        }
        i += 1;
    }
    let root = root.ok_or("--root <dir> is required")?;
    Ok((root, quota_mib))
}

fn cmd_cache(action: &str, args: &[String]) -> Result<(), String> {
    let (root, quota_mib) = parse_cache_args(args)?;
    let config = match quota_mib {
        Some(mib) => CacheConfig::from_quota_mib(&root, mib),
        None => Ok(CacheConfig::default_at(&root)),
    }
    .map_err(|e| e.to_string())?;
    let mut cache = DiskCache::open(config).map_err(|e| e.to_string())?;
    if action == "status" {
        println!("{}", format_status(&cache.status()));
    } else {
        let report = cache.gc(unix_now()).map_err(|e| e.to_string())?;
        println!(
            "gc removed_entries={} removed_objects={} removed_parts={} freed_bytes={} total_mib={:.2} quota_mib={:.2} pinned={}",
            report.removed_entries,
            report.removed_objects,
            report.removed_parts,
            report.freed_bytes,
            report.total_bytes as f64 / (1024.0 * 1024.0),
            report.quota_bytes as f64 / (1024.0 * 1024.0),
            report.pinned
        );
    }
    Ok(())
}
