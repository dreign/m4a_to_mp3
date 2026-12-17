use anyhow::{anyhow, bail, Context, Result};
use clap::Parser;
use m4a2mp3::{check_ffmpeg, convert, find_ffmpeg, is_m4a, ConvertOptions};
use std::ffi::OsString;
use std::io::Write;
use std::path::{Path, PathBuf};

/// 用 ffmpeg 将 M4A（AAC）音频转换为 MP3（libmp3lame）。
#[derive(Parser, Debug)]
#[command(name = "m4a2mp3", version, about, long_about = None)]
struct Args {
    /// 输入的一个或多个 M4A 文件 / 目录
    #[arg(required = true, value_name = "PATH")]
    inputs: Vec<PathBuf>,

    /// 输出目录（默认与输入文件同目录）
    #[arg(short, long, value_name = "DIR")]
    output: Option<PathBuf>,

    /// CBR 码率，例如 128k / 192k / 320k
    #[arg(short, long, value_name = "BITRATE", default_value = "192k", conflicts_with = "quality")]
    bitrate: String,

    /// VBR 质量等级 0（最好）~ 9（最小），例如 2
    #[arg(short, long, value_name = "LEVEL", value_parser = clap::value_parser!(u8).range(0..=9))]
    quality: Option<u8>,

    /// 递归扫描子目录中的 M4A 文件
    #[arg(short, long)]
    recursive: bool,

    /// 覆盖已存在的 MP3 文件（默认跳过）
    #[arg(long)]
    overwrite: bool,

    /// 保留专辑封面（将内嵌图片作为 MP3 封面写入）
    #[arg(long)]
    cover_art: bool,

    /// ffmpeg 可执行文件路径（默认从 PATH / FFMPEG 环境变量查找）
    #[arg(long, value_name = "PATH")]
    ffmpeg: Option<PathBuf>,

    /// 显示 ffmpeg 自身的详细输出
    #[arg(short, long)]
    verbose: bool,

    /// 只打印将要执行的操作，不实际转换
    #[arg(long)]
    dry_run: bool,
}

fn main() -> Result<()> {
    let args = Args::parse();
    let ffmpeg = find_ffmpeg(args.ffmpeg.as_deref())?;
    check_ffmpeg(&ffmpeg)?;

    let files = collect_inputs(&args)?;
    if files.is_empty() {
        println!("没有找到需要转换的 M4A 文件。");
        return Ok(());
    }

    let base = common_base(&files);
    let total = files.len();
    let (mut ok, mut skipped, mut failed) = (0usize, 0usize, 0usize);

    println!("找到 {} 个 M4A 文件，开始转换……\n", total);

    for (i, input) in files.iter().enumerate() {
        let output = output_path(input, base.as_deref(), &args)?;
        print!("[{}/{}] {} -> {} ... ", i + 1, total, input.display(), output.display());
        std::io::stdout().flush()?;

        if args.dry_run {
            println!("(试运行)");
            continue;
        }
        if output.exists() && !args.overwrite {
            println!("跳过（已存在）");
            skipped += 1;
            continue;
        }

        let opts = ConvertOptions {
            bitrate: Some(args.bitrate.clone()),
            quality: args.quality,
            cover_art: args.cover_art,
            verbose: args.verbose,
        };
        match convert(&ffmpeg, input, &output, &opts) {
            Ok(()) => {
                println!("完成");
                ok += 1;
            }
            Err(e) => {
                println!("失败\n        原因: {}", e);
                let _ = std::fs::remove_file(&output);
                failed += 1;
            }
        }
    }

    println!(
        "\n转换结束：成功 {}，跳过 {}，失败 {}，共 {} 个文件。",
        ok, skipped, failed, total
    );
    if failed > 0 {
        std::process::exit(1);
    }
    Ok(())
}

fn collect_inputs(args: &Args) -> Result<Vec<PathBuf>> {
    let mut files = Vec::new();

    for input in &args.inputs {
        if !input.exists() {
            bail!("输入路径不存在: {}", input.display());
        }

        if input.is_file() {
            if is_m4a(input) {
                files.push(input.clone());
            } else {
                eprintln!("提示：跳过非 M4A 文件: {}", input.display());
            }
        } else if input.is_dir() {
            let max_depth = if args.recursive { usize::MAX } else { 1 };
            walk_dir(input, max_depth, 0, &mut files)?;
        }
    }

    files.sort();
    files.dedup();
    Ok(files)
}

fn walk_dir(dir: &Path, max_depth: usize, depth: usize, out: &mut Vec<PathBuf>) -> Result<()> {
    let entries =
        std::fs::read_dir(dir).with_context(|| format!("无法读取目录: {}", dir.display()))?;

    for entry in entries {
        let entry = entry.with_context(|| format!("读取目录条目失败: {}", dir.display()))?;
        let path = entry.path();
        if path.is_dir() {
            if depth + 1 < max_depth {
                walk_dir(&path, max_depth, depth + 1, out)?;
            }
        } else if path.is_file() && is_m4a(&path) {
            out.push(path);
        }
    }
    Ok(())
}

/// 找出所有输入路径的最长公共父目录，用于在执行 `-o` 时保留相对目录结构。
fn common_base(paths: &[PathBuf]) -> Option<PathBuf> {
    let mut parts: Vec<OsString> = Vec::new();

    for (i, p) in paths.iter().enumerate() {
        let parent = p.parent()?;
        let comps: Vec<OsString> = parent
            .components()
            .map(|c| c.as_os_str().to_os_string())
            .collect();
        if i == 0 {
            parts = comps;
        } else {
            let mut n = 0;
            while n < parts.len() && n < comps.len() && parts[n] == comps[n] {
                n += 1;
            }
            parts.truncate(n);
        }
    }

    if parts.is_empty() {
        return None;
    }
    let mut base = PathBuf::new();
    for part in parts {
        base.push(part);
    }
    Some(base)
}

fn output_path(input: &Path, base: Option<&Path>, args: &Args) -> Result<PathBuf> {
    if let Some(dir) = &args.output {
        let rel = match base {
            Some(b) => input.strip_prefix(b).unwrap_or(input),
            None => Path::new(
                input
                    .file_name()
                    .ok_or_else(|| anyhow!("无法获取文件名: {}", input.display()))?,
            ),
        };
        Ok(dir.join(rel).with_extension("mp3"))
    } else {
        Ok(input.with_extension("mp3"))
    }
}
