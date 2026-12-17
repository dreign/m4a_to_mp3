//! m4a2mp3 的共享转换逻辑，供 CLI 与 GUI 两个入口复用。

use anyhow::{bail, Context, Result};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Command;

/// 转换参数。
#[derive(Clone)]
pub struct ConvertOptions {
    /// CBR 码率，例如 "192k"；为 None 时使用 VBR。
    pub bitrate: Option<String>,
    /// VBR 质量等级 0（最好）~ 9（最小）。
    pub quality: Option<u8>,
    /// 是否保留内嵌专辑封面。
    pub cover_art: bool,
    /// 是否显示 ffmpeg 的详细输出。
    pub verbose: bool,
}

/// 判断扩展名是否为 .m4a（忽略大小写）。
pub fn is_m4a(path: &Path) -> bool {
    path.extension()
        .and_then(OsStr::to_str)
        .map(|e| e.eq_ignore_ascii_case("m4a"))
        .unwrap_or(false)
}

/// 按指定的优先级查找 ffmpeg：显式路径 -> FFMPEG 环境变量 -> PATH。
pub fn find_ffmpeg(explicit: Option<&Path>) -> Result<PathBuf> {
    if let Some(p) = explicit {
        return Ok(p.to_path_buf());
    }
    if let Ok(v) = std::env::var("FFMPEG") {
        if !v.trim().is_empty() {
            return Ok(PathBuf::from(v.trim()));
        }
    }
    if let Some(path_env) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_env) {
            for name in ["ffmpeg.exe", "ffmpeg"] {
                let candidate = dir.join(name);
                if candidate.is_file() {
                    return Ok(candidate);
                }
            }
        }
    }
    Ok(PathBuf::from("ffmpeg"))
}

/// 检查 ffmpeg 是否可运行。
pub fn check_ffmpeg(ffmpeg: &Path) -> Result<()> {
    match Command::new(ffmpeg).arg("-version").output() {
        Ok(out) if out.status.success() => Ok(()),
        _ => bail!(
            "无法运行 ffmpeg（{}）。请指定 ffmpeg 路径，或把它加入 PATH。",
            ffmpeg.display()
        ),
    }
}

/// 执行单个文件的转换。
pub fn convert(ffmpeg: &Path, input: &Path, output: &Path, opts: &ConvertOptions) -> Result<()> {
    if let Some(parent) = output.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("无法创建输出目录: {}", parent.display()))?;
    }

    let mut cmd = Command::new(ffmpeg);
    cmd.arg("-hide_banner")
        .arg("-nostdin")
        .arg("-loglevel")
        .arg(if opts.verbose { "info" } else { "error" })
        .arg("-y")
        .arg("-i")
        .arg(input)
        .arg("-map_metadata")
        .arg("0");

    if opts.cover_art {
        cmd.arg("-map")
            .arg("0:a:0")
            .arg("-map")
            .arg("0:v:0?")
            .arg("-c:v")
            .arg("copy")
            .arg("-id3v2_version")
            .arg("3")
            .arg("-metadata:s:v")
            .arg("title=Album cover")
            .arg("-metadata:s:v")
            .arg("comment=Cover (front)");
    } else {
        cmd.arg("-vn").arg("-id3v2_version").arg("3");
    }

    cmd.arg("-codec:a").arg("libmp3lame");
    if let Some(q) = opts.quality {
        cmd.arg("-q:a").arg(q.to_string());
    } else {
        let bitrate = opts.bitrate.as_deref().unwrap_or("192k");
        cmd.arg("-b:a").arg(bitrate);
    }
    cmd.arg(output);

    if opts.verbose {
        let status = cmd
            .status()
            .with_context(|| format!("无法启动 ffmpeg: {}", ffmpeg.display()))?;
        if !status.success() {
            bail!("ffmpeg 转换失败（退出码 {:?}）", status.code());
        }
    } else {
        let result = cmd
            .output()
            .with_context(|| format!("无法启动 ffmpeg: {}", ffmpeg.display()))?;
        if !result.status.success() {
            let stderr = String::from_utf8_lossy(&result.stderr);
            bail!("ffmpeg 转换失败：{}", stderr.trim());
        }
    }
    Ok(())
}

/// 生成输出路径：文件名（不含扩展名）+ .mp3，放入指定目录。
pub fn output_in_dir(input: &Path, out_dir: &Path) -> PathBuf {
    let stem = input.file_stem().unwrap_or_else(|| OsStr::new("output"));
    out_dir.join(format!("{}.mp3", stem.to_string_lossy()))
}

/// 若目标文件已存在，追加 _1 / _2 … 直到不冲突；返回最终路径。
pub fn avoid_collision(path: &Path) -> PathBuf {
    if !path.exists() {
        return path.to_path_buf();
    }
    let stem = path.file_stem().unwrap_or_else(|| OsStr::new("output"));
    let ext = path.extension().unwrap_or_else(|| OsStr::new("mp3"));
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    for i in 1..10_000 {
        let candidate = parent.join(format!("{}_{}.{}", stem.to_string_lossy(), i, ext.to_string_lossy()));
        if !candidate.exists() {
            return candidate;
        }
    }
    path.to_path_buf()
}
