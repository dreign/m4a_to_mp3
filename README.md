# m4a2mp3

用 Rust 编写的 M4A → MP3 转换工具，提供**图形界面**和**命令行**两个版本。Rust 负责交互、文件扫描、路径处理与错误处理；音频编解码交给 `ffmpeg`（AAC 解码 + libmp3lame 编码），兼容性与音质有保障。

## 前置要求

- **Rust**（用于编译，stable 1.95+；GUI 依赖需要较新版本）
- **ffmpeg**：需包含 `libmp3lame` 编码器。可用 `ffmpeg -encoders | grep libmp3lame` 验证。

工具会按以下顺序查找 ffmpeg：

1. `FFMPEG` 环境变量
2. 系统 `PATH`

## 编译

```bash
cd m4a2mp3
cargo build --release
# 产物：
#   target/release/m4a2mp3-gui.exe  图形界面版
#   target/release/m4a2mp3.exe      命令行版
```

## 图形界面（推荐）

直接双击运行 `target/release/m4a2mp3-gui.exe`：

- **添加文件**：点击「选择文件…」多选，或点击「选择文件夹…」批量导入（文件夹会递归扫描 M4A）；也可以直接把文件/文件夹**拖入窗口**。
- **自动转换**：文件加入队列后自动在后台转换，界面实时显示每个文件的状态（待转换 / 转换中 / 完成 / 失败）。
- **自动保存**：转换好的 MP3 自动保存到默认目录 `文档/m4a2mp3`，可点「更改…」自定义。同名文件会自动编号，不会互相覆盖。
- **选项**：码率（128k/192k/256k/320k）、VBR 质量模式、保留专辑封面；失败的项可点「重试失败项」重新转换。

## 命令行用法

```bash
# 单个文件（输出到同目录）
m4a2mp3 song.m4a

# 多个文件，指定输出目录
m4a2mp3 a.m4a b.m4a -o ./mp3

# 转换整个目录（不递归）
m4a2mp3 ./music -o ./mp3

# 递归扫描子目录，并保留目录结构
m4a2mp3 ./music -o ./mp3 -r

# 指定 320k 码率，覆盖已存在文件
m4a2mp3 ./music -b 320k --overwrite

# 使用 VBR 质量等级 2（约 190kbps）
m4a2mp3 song.m4a -q 2

# 保留专辑封面
m4a2mp3 song.m4a --cover-art

# 先看看会转换哪些文件
m4a2mp3 ./music -r --dry-run
```

## 全部参数

| 参数 | 说明 |
| --- | --- |
| `<PATH>...` | 输入的一个或多个 M4A 文件 / 目录（必填） |
| `-o, --output <DIR>` | 输出目录，默认与输入文件同目录 |
| `-b, --bitrate <BITRATE>` | CBR 码率，默认 `192k`；与 `-q` 互斥 |
| `-q, --quality <LEVEL>` | VBR 质量 0~9，越小音质越好 |
| `-r, --recursive` | 递归扫描子目录 |
| `--overwrite` | 覆盖已存在的 MP3（默认跳过） |
| `--cover-art` | 保留内嵌专辑封面 |
| `--ffmpeg <PATH>` | 指定 ffmpeg 可执行文件路径 |
| `-v, --verbose` | 显示 ffmpeg 详细输出 |
| `--dry-run` | 只打印计划，不实际转换 |

## 行为说明

- 扩展名匹配不区分大小写（`.m4a` / `.M4A`）。
- 指定 `-o` 时会以所有输入的公共父目录为基准保留相对路径，避免同名文件互相覆盖。
- 默认不覆盖已存在的 MP3；转换失败会自动清理残留的半成品文件。
- 若存在失败项，程序最终返回非零退出码，方便在脚本中判断。
