//! M4A → MP3 图形界面：多选 / 拖入文件，自动转换并保存到默认目录。

use eframe::egui;
use m4a2mp3::{
    avoid_collision, check_ffmpeg, convert, find_ffmpeg, is_m4a, output_in_dir, ConvertOptions,
};
use rfd::FileDialog;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};

#[derive(Clone, Copy, PartialEq)]
enum Status {
    Pending,
    Converting,
    Done,
    Failed,
}

struct Item {
    path: PathBuf,
    output: PathBuf,
    status: Status,
    detail: String,
}

enum Progress {
    Started(usize),
    Finished(usize, Result<String, String>),
}

struct Job {
    index: usize,
    input: PathBuf,
    output: PathBuf,
    ffmpeg: PathBuf,
    opts: ConvertOptions,
}

struct App {
    items: Vec<Item>,
    out_dir: PathBuf,
    bitrate: String,
    use_vbr: bool,
    quality: u8,
    cover_art: bool,
    ffmpeg: PathBuf,
    ffmpeg_error: Option<String>,
    job_tx: Sender<Job>,
    progress_rx: Receiver<Progress>,
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        setup_fonts(&cc.egui_ctx);

        let ffmpeg = find_ffmpeg(None).unwrap_or_else(|_| PathBuf::from("ffmpeg"));
        let ffmpeg_error = check_ffmpeg(&ffmpeg).err().map(|e| e.to_string());

        let (job_tx, job_rx) = channel::<Job>();
        let (progress_tx, progress_rx) = channel::<Progress>();

        // 后台工作线程：常驻等待任务，逐个转换并把进度发回 UI。
        std::thread::spawn(move || {
            while let Ok(job) = job_rx.recv() {
                let _ = progress_tx.send(Progress::Started(job.index));
                let result = convert(&job.ffmpeg, &job.input, &job.output, &job.opts)
                    .map(|_| job.output.to_string_lossy().into_owned())
                    .map_err(|e| e.to_string());
                let _ = progress_tx.send(Progress::Finished(job.index, result));
            }
        });

        Self {
            items: Vec::new(),
            out_dir: default_output_dir(),
            bitrate: "320k".to_owned(),
            use_vbr: false,
            quality: 2,
            cover_art: false,
            ffmpeg,
            ffmpeg_error,
            job_tx,
            progress_rx,
        }
    }

    fn current_opts(&self) -> ConvertOptions {
        ConvertOptions {
            bitrate: if self.use_vbr { None } else { Some(self.bitrate.clone()) },
            quality: if self.use_vbr { Some(self.quality) } else { None },
            cover_art: self.cover_art,
            verbose: false,
        }
    }

    fn add_paths(&mut self, paths: Vec<PathBuf>) {
        for path in paths {
            if path.is_dir() {
                let mut found = Vec::new();
                collect_m4a(&path, &mut found);
                for p in found {
                    self.add_one(p);
                }
            } else if path.is_file() && is_m4a(&path) {
                self.add_one(path);
            }
        }
    }

    fn add_one(&mut self, path: PathBuf) {
        if self.items.iter().any(|it| it.path == path) {
            return;
        }
        let output = avoid_collision(&output_in_dir(&path, &self.out_dir));
        let index = self.items.len();
        self.items.push(Item {
            path: path.clone(),
            output: output.clone(),
            status: Status::Pending,
            detail: String::new(),
        });

        if let Some(err) = &self.ffmpeg_error {
            if let Some(item) = self.items.get_mut(index) {
                item.status = Status::Failed;
                item.detail = err.clone();
            }
            return;
        }

        let job = Job {
            index,
            input: path,
            output,
            ffmpeg: self.ffmpeg.clone(),
            opts: self.current_opts(),
        };
        let _ = self.job_tx.send(job);
    }

    fn retry_failed(&mut self) {
        if self.ffmpeg_error.is_some() {
            return;
        }
        let opts = self.current_opts();
        let ffmpeg = self.ffmpeg.clone();
        let failed: Vec<usize> = self
            .items
            .iter()
            .enumerate()
            .filter(|(_, it)| it.status == Status::Failed)
            .map(|(i, _)| i)
            .collect();
        for index in failed {
            let item = &mut self.items[index];
            item.status = Status::Pending;
            item.detail.clear();
            let job = Job {
                index,
                input: item.path.clone(),
                output: item.output.clone(),
                ffmpeg: ffmpeg.clone(),
                opts: opts.clone(),
            };
            let _ = self.job_tx.send(job);
        }
    }
}

fn collect_m4a(dir: &Path, out: &mut Vec<PathBuf>) {
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                collect_m4a(&path, out);
            } else if path.is_file() && is_m4a(&path) {
                out.push(path);
            }
        }
    }
    out.sort();
}

fn default_output_dir() -> PathBuf {
    let home = std::env::var("USERPROFILE")
        .or_else(|_| std::env::var("HOME"))
        .unwrap_or_else(|_| ".".to_owned());
    Path::new(&home).join("Documents").join("m4a2mp3")
}

fn setup_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let candidates = [
        "C:/Windows/Fonts/simhei.ttf",
        "C:/Windows/Fonts/msyh.ttf",
        "C:/Windows/Fonts/msyh.ttc",
        "C:/Windows/Fonts/simsun.ttc",
        "/System/Library/Fonts/PingFang.ttc",
        "/usr/share/fonts/truetype/noto/NotoSansCJK-Regular.ttc",
    ];
    for path in candidates {
        if let Ok(bytes) = std::fs::read(path) {
            fonts.font_data.insert(
                "cjk".to_owned(),
                std::sync::Arc::new(egui::FontData::from_owned(bytes)),
            );
            fonts
                .families
                .entry(egui::FontFamily::Proportional)
                .or_default()
                .insert(0, "cjk".to_owned());
            fonts
                .families
                .entry(egui::FontFamily::Monospace)
                .or_default()
                .insert(0, "cjk".to_owned());
            break;
        }
    }
    ctx.set_fonts(fonts);
}

fn status_text(status: Status) -> (&'static str, egui::Color32) {
    match status {
        Status::Pending => ("待转换", egui::Color32::GRAY),
        Status::Converting => ("转换中…", egui::Color32::from_rgb(230, 170, 40)),
        Status::Done => ("完成", egui::Color32::from_rgb(60, 190, 110)),
        Status::Failed => ("失败", egui::Color32::from_rgb(230, 80, 80)),
    }
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // 收取后台进度
        while let Ok(msg) = self.progress_rx.try_recv() {
            match msg {
                Progress::Started(i) => {
                    if let Some(item) = self.items.get_mut(i) {
                        item.status = Status::Converting;
                    }
                }
                Progress::Finished(i, result) => {
                    if let Some(item) = self.items.get_mut(i) {
                        match result {
                            Ok(path) => {
                                item.status = Status::Done;
                                item.detail = path;
                            }
                            Err(err) => {
                                item.status = Status::Failed;
                                item.detail = err;
                            }
                        }
                    }
                }
            }
        }

        // 处理拖入窗口的文件 / 文件夹
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .collect()
        });
        if !dropped.is_empty() {
            self.add_paths(dropped);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let _ = &ctx;
        let done = self.items.iter().filter(|it| it.status == Status::Done).count();
        let failed = self.items.iter().filter(|it| it.status == Status::Failed).count();
        let converting = self.items.iter().filter(|it| it.status == Status::Converting).count();

        egui::CentralPanel::default().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.heading("M4A → MP3 转换器");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(format!("完成 {} · 失败 {} · 进行中 {}", done, failed, converting));
                });
            });
            ui.separator();

            ui.horizontal(|ui| {
                if ui.button("选择文件…").clicked() {
                    if let Some(files) = FileDialog::new()
                        .add_filter("M4A 音频", &["m4a"])
                        .pick_files()
                    {
                        self.add_paths(files);
                    }
                }
                if ui.button("选择文件夹…").clicked() {
                    if let Some(dir) = FileDialog::new().pick_folder() {
                        self.add_paths(vec![dir]);
                    }
                }
                if ui.button("重试失败项").clicked() {
                    self.retry_failed();
                }
                if ui.button("清空列表").clicked() {
                    self.items.clear();
                }
            });

            if let Some(err) = &self.ffmpeg_error {
                ui.colored_label(egui::Color32::RED, format!("ffmpeg 不可用：{}", err));
            }

            ui.add_space(4.0);
            egui::Frame::new()
                .fill(egui::Color32::from_rgba_unmultiplied(90, 140, 200, 18))
                .stroke(egui::Stroke::new(1.5, egui::Color32::from_rgb(90, 140, 200)))
                .inner_margin(egui::Margin::symmetric(12, 16))
                .show(ui, |ui| {
                    ui.vertical_centered(|ui| {
                        ui.label("将 M4A 文件或文件夹拖到窗口即可自动转换");
                    });
                });

            ui.add_space(6.0);
            ui.label("转换队列：");
            egui::ScrollArea::vertical().show(ui, |ui| {
                if self.items.is_empty() {
                    ui.label("（暂无文件）");
                }
                for item in &self.items {
                    let (label, color) = status_text(item.status);
                    ui.horizontal(|ui| {
                        ui.label(
                            item.path
                                .file_name()
                                .unwrap_or_default()
                                .to_string_lossy(),
                        );
                        ui.colored_label(color, label);
                        ui.label(
                            egui::RichText::new(&item.detail)
                                .small()
                                .color(egui::Color32::GRAY),
                        );
                    });
                }
            });

            ui.separator();
            ui.horizontal(|ui| {
                ui.label("保存目录：");
                ui.label(self.out_dir.to_string_lossy());
                if ui.button("更改…").clicked() {
                    if let Some(dir) = FileDialog::new().set_directory(&self.out_dir).pick_folder() {
                        self.out_dir = dir;
                    }
                }
            });
            ui.horizontal(|ui| {
                let selected = self.bitrate.clone();
                egui::ComboBox::from_label("码率")
                    .selected_text(selected)
                    .show_ui(ui, |ui| {
                        for b in ["128k", "192k", "256k", "320k"] {
                            ui.selectable_value(&mut self.bitrate, b.to_owned(), b);
                        }
                    });
                ui.checkbox(&mut self.use_vbr, "使用 VBR 质量");
                if self.use_vbr {
                    ui.add(egui::Slider::new(&mut self.quality, 0..=9).text("等级(0最好)"));
                }
                ui.checkbox(&mut self.cover_art, "保留封面");
            });
            ui.label(
                egui::RichText::new("添加的文件会自动转换，MP3 将保存到上面的目录（同名自动编号）")
                    .small()
                    .color(egui::Color32::GRAY),
            );
        });
    }
}

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([900.0, 640.0])
            .with_min_inner_size([640.0, 420.0]),
        ..Default::default()
    };
    eframe::run_native(
        "M4A → MP3 转换器",
        options,
        Box::new(|cc| Ok(Box::new(App::new(cc)))),
    )
}
