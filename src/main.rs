#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use eframe::egui;
use std::{
    io::{BufRead, BufReader, Cursor, Read},
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex},
    thread,
};

const YTDLP_URL: &str = "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp.exe";
const FFMPEG_URL: &str =
    "https://github.com/yt-dlp/FFmpeg-Builds/releases/latest/download/ffmpeg-master-latest-win64-gpl.zip";

#[derive(Clone, Copy, PartialEq)]
enum Format {
    Mp3,
    Mp4,
    Mov,
}

#[derive(Default)]
struct Shared {
    log: Vec<String>,
    progress: f32,
    status: String,
    busy: bool,
    setting_up: bool,
}

impl Shared {
    fn push(&mut self, line: impl Into<String>) {
        self.log.push(line.into());
        if self.log.len() > 600 {
            self.log.drain(0..100);
        }
    }
}

type SharedRef = Arc<Mutex<Shared>>;
type ChildRef = Arc<Mutex<Option<Child>>>;

fn exe_name(name: &str) -> String {
    if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_string()
    }
}

fn tools_dir() -> PathBuf {
    dirs::data_local_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("treekgrab")
        .join("bin")
}

fn find_tool(name: &str) -> Option<PathBuf> {
    let local = tools_dir().join(exe_name(name));
    if local.exists() {
        return Some(local);
    }
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|p| p.join(exe_name(name)))
        .find(|p| p.exists())
}

fn hide_window(_cmd: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        _cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
}

fn agent() -> Result<ureq::Agent, String> {
    let tls = native_tls::TlsConnector::new().map_err(|e| e.to_string())?;
    Ok(ureq::AgentBuilder::new()
        .tls_connector(Arc::new(tls))
        .user_agent("treekgrab/0.1")
        .build())
}

fn download_bytes(url: &str, shared: &SharedRef, ctx: &egui::Context, label: &str) -> Result<Vec<u8>, String> {
    let resp = agent()?.get(url).call().map_err(|e| e.to_string())?;
    let total: Option<usize> = resp.header("Content-Length").and_then(|v| v.parse().ok());
    let mut reader = resp.into_reader();
    let mut buf = Vec::with_capacity(total.unwrap_or(8 << 20));
    let mut chunk = [0u8; 64 * 1024];
    loop {
        let n = reader.read(&mut chunk).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(t) = total {
            let mut s = shared.lock().unwrap();
            s.progress = buf.len() as f32 / t as f32;
            s.status = format!(
                "{label}: {:.1} / {:.1} MB",
                buf.len() as f32 / 1e6,
                t as f32 / 1e6
            );
        }
        ctx.request_repaint();
    }
    Ok(buf)
}

fn setup_tools(shared: SharedRef, ctx: egui::Context) {
    {
        let mut s = shared.lock().unwrap();
        s.setting_up = true;
        s.progress = 0.0;
    }
    let result = (|| -> Result<(), String> {
        let dir = tools_dir();
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;

        if find_tool("yt-dlp").is_none() {
            let data = download_bytes(YTDLP_URL, &shared, &ctx, "Downloading yt-dlp")?;
            std::fs::write(dir.join(exe_name("yt-dlp")), data).map_err(|e| e.to_string())?;
            shared.lock().unwrap().push("yt-dlp installed.");
        }

        if find_tool("ffmpeg").is_none() {
            let data = download_bytes(FFMPEG_URL, &shared, &ctx, "Downloading ffmpeg")?;
            shared.lock().unwrap().status = "Extracting ffmpeg...".into();
            ctx.request_repaint();
            let mut zip = zip::ZipArchive::new(Cursor::new(data)).map_err(|e| e.to_string())?;
            for i in 0..zip.len() {
                let mut f = zip.by_index(i).map_err(|e| e.to_string())?;
                let name = f.name().replace('\\', "/");
                for tool in ["ffmpeg.exe", "ffprobe.exe"] {
                    if name.ends_with(&format!("/bin/{tool}")) {
                        let mut out = Vec::new();
                        f.read_to_end(&mut out).map_err(|e| e.to_string())?;
                        std::fs::write(dir.join(tool), out).map_err(|e| e.to_string())?;
                    }
                }
            }
            if find_tool("ffmpeg").is_none() {
                return Err("ffmpeg.exe not found in archive".into());
            }
            shared.lock().unwrap().push("ffmpeg installed.");
        }
        Ok(())
    })();

    let mut s = shared.lock().unwrap();
    s.setting_up = false;
    s.progress = 0.0;
    match result {
        Ok(()) => s.status = "Ready.".into(),
        Err(e) => {
            s.status = "Setup failed.".into();
            s.push(format!("Setup error: {e}"));
        }
    }
    ctx.request_repaint();
}

struct Job {
    urls: Vec<String>,
    format: Format,
    mp3_kbps: &'static str,
    mp4_height: Option<u32>,
    playlist: bool,
    out_dir: PathBuf,
}

fn run_job(job: Job, shared: SharedRef, child_ref: ChildRef, ctx: egui::Context) {
    shared.lock().unwrap().busy = true;
    // Auto-install yt-dlp / ffmpeg if either is missing.
    if find_tool("yt-dlp").is_none() || find_tool("ffmpeg").is_none() {
        setup_tools(shared.clone(), ctx.clone());
    }
    {
        let mut s = shared.lock().unwrap();
        s.progress = 0.0;
        s.status = "Starting...".into();
    }

    let result = (|| -> Result<bool, String> {
        let ytdlp = find_tool("yt-dlp").ok_or("yt-dlp not found")?;
        let ffmpeg = find_tool("ffmpeg").ok_or("ffmpeg not found")?;
        std::fs::create_dir_all(&job.out_dir).map_err(|e| e.to_string())?;

        let mut cmd = Command::new(ytdlp);
        cmd.arg("--newline")
            .arg("--no-colors")
            .arg("--windows-filenames")
            .arg("--embed-metadata")
            .args(["--progress-template", "download:[dl] %(progress._percent_str)s|%(progress._speed_str)s|%(progress._eta_str)s"])
            .arg("--ffmpeg-location")
            .arg(ffmpeg.parent().unwrap())
            .arg("-P")
            .arg(&job.out_dir)
            .args(["-o", "%(title).150B [%(id)s].%(ext)s"])
            .arg(if job.playlist { "--yes-playlist" } else { "--no-playlist" });

        match job.format {
            Format::Mp3 => {
                cmd.args(["-x", "--audio-format", "mp3", "--audio-quality"])
                    .arg(format!("{}K", job.mp3_kbps));
            }
            Format::Mp4 | Format::Mov => {
                let fmt = match job.mp4_height {
                    Some(h) => format!(
                        "bv*[height<={h}][vcodec^=avc1]+ba[ext=m4a]/b[height<={h}][ext=mp4]/bv*[height<={h}]+ba/b[height<={h}]"
                    ),
                    None => "bv*[vcodec^=avc1]+ba[ext=m4a]/b[ext=mp4]/bv*+ba/b".to_string(),
                };
                cmd.args(["-f", &fmt, "--merge-output-format", "mp4"]);
                if job.format == Format::Mov {
                    cmd.args(["--remux-video", "mov"]);
                }
            }
        }
        cmd.arg("--").args(&job.urls);
        cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
        hide_window(&mut cmd);

        let mut child = cmd.spawn().map_err(|e| format!("Failed to start yt-dlp: {e}"))?;
        let stdout = child.stdout.take().unwrap();
        let stderr = child.stderr.take().unwrap();
        *child_ref.lock().unwrap() = Some(child);

        let sh = shared.clone();
        let cx = ctx.clone();
        let err_thread = thread::spawn(move || {
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                sh.lock().unwrap().push(line);
                cx.request_repaint();
            }
        });

        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            let mut s = shared.lock().unwrap();
            if let Some(rest) = line.strip_prefix("[dl]") {
                let parts: Vec<&str> = rest.split('|').map(str::trim).collect();
                if let Some(p) = parts.first().and_then(|p| p.trim_end_matches('%').trim().parse::<f32>().ok()) {
                    s.progress = (p / 100.0).clamp(0.0, 1.0);
                }
                s.status = format!(
                    "Downloading  {}  |  {}  |  ETA {}",
                    parts.first().unwrap_or(&"?"),
                    parts.get(1).unwrap_or(&"?"),
                    parts.get(2).unwrap_or(&"?")
                );
            } else {
                if line.starts_with("[ExtractAudio]") {
                    s.status = "Converting to MP3...".into();
                } else if line.starts_with("[Merger]") {
                    s.status = "Merging video and audio...".into();
                } else if line.starts_with("[VideoRemuxer]") {
                    s.status = "Converting to MOV...".into();
                }
                s.push(line);
            }
            drop(s);
            ctx.request_repaint();
        }
        let _ = err_thread.join();

        let mut guard = child_ref.lock().unwrap();
        let ok = match guard.as_mut() {
            Some(c) => c.wait().map(|s| s.success()).unwrap_or(false),
            None => false,
        };
        *guard = None;
        Ok(ok)
    })();

    let mut s = shared.lock().unwrap();
    s.busy = false;
    match result {
        Ok(true) => {
            s.progress = 1.0;
            s.status = "Done!".into();
        }
        Ok(false) => s.status = "Finished with errors or cancelled (see log).".into(),
        Err(e) => {
            s.status = "Error".into();
            s.push(e);
        }
    }
    ctx.request_repaint();
}

fn run_update(shared: SharedRef, ctx: egui::Context) {
    shared.lock().unwrap().busy = true;
    if let Some(y) = find_tool("yt-dlp") {
        let mut cmd = Command::new(y);
        cmd.arg("-U").stdout(Stdio::piped()).stderr(Stdio::piped());
        hide_window(&mut cmd);
        match cmd.output() {
            Ok(o) => {
                let mut s = shared.lock().unwrap();
                for l in String::from_utf8_lossy(&o.stdout).lines().chain(String::from_utf8_lossy(&o.stderr).lines()) {
                    s.push(l.to_string());
                }
                s.status = "Update check finished.".into();
            }
            Err(e) => shared.lock().unwrap().push(format!("Update failed: {e}")),
        }
    }
    shared.lock().unwrap().busy = false;
    ctx.request_repaint();
}

fn default_out_dir() -> PathBuf {
    let base = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|p| p.to_path_buf()))
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("downloads")
}

fn config_file() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("treekgrab")
        .join("output_dir.txt")
}

fn load_out_dir() -> PathBuf {
    std::fs::read_to_string(config_file())
        .ok()
        .map(|t| PathBuf::from(t.trim()))
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(default_out_dir)
}

fn save_out_dir(p: &PathBuf) {
    let f = config_file();
    if let Some(d) = f.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let _ = std::fs::write(f, p.to_string_lossy().as_bytes());
}

fn open_folder(p: &PathBuf) {
    let opener = if cfg!(windows) { "explorer" } else { "xdg-open" };
    let _ = Command::new(opener).arg(p).spawn();
}

struct App {
    urls: String,
    format: Format,
    mp3_q: usize,
    mp4_q: usize,
    playlist: bool,
    out_dir: PathBuf,
    shared: SharedRef,
    child: ChildRef,
}

const MP3_Q: [&str; 4] = ["320", "256", "192", "128"];
const MP4_Q: [(&str, Option<u32>); 5] = [
    ("Best available", None),
    ("1080p", Some(1080)),
    ("720p", Some(720)),
    ("480p", Some(480)),
    ("360p", Some(360)),
];

impl App {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        cc.egui_ctx.set_visuals(egui::Visuals::dark());
        let app = App {
            urls: String::new(),
            format: Format::Mp3,
            mp3_q: 0,
            mp4_q: 0,
            playlist: false,
            out_dir: load_out_dir(),
            shared: Arc::new(Mutex::new(Shared {
                status: "Ready.".into(),
                ..Default::default()
            })),
            child: Arc::new(Mutex::new(None)),
        };
        if find_tool("yt-dlp").is_none() || find_tool("ffmpeg").is_none() {
            // Auto-install on first launch.
            let (sh, cx) = (app.shared.clone(), cc.egui_ctx.clone());
            thread::spawn(move || setup_tools(sh, cx));
        }
        app
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        let (busy, setting_up, progress, status, log) = {
            let s = self.shared.lock().unwrap();
            (s.busy, s.setting_up, s.progress, s.status.clone(), s.log.clone())
        };
        let locked = busy || setting_up;

        egui::CentralPanel::default().show(ctx, |ui| {
            ui.heading("TreekGrab");
            ui.label("Paste one or more links (one per line):");
            ui.add_enabled(
                !locked,
                egui::TextEdit::multiline(&mut self.urls)
                    .desired_rows(3)
                    .desired_width(f32::INFINITY)
                    .hint_text("Paste a video link here..."),
            );
            ui.add_space(6.0);

            ui.add_enabled_ui(!locked, |ui| {
                ui.horizontal(|ui| {
                    ui.label("Format:");
                    ui.radio_value(&mut self.format, Format::Mp3, "MP3 (audio)");
                    ui.radio_value(&mut self.format, Format::Mp4, "MP4 (video)");
                    ui.radio_value(&mut self.format, Format::Mov, "MOV (video)");
                    ui.separator();
                    ui.label("Quality:");
                    match self.format {
                        Format::Mp3 => egui::ComboBox::from_id_salt("q3")
                            .selected_text(format!("{} kbps", MP3_Q[self.mp3_q]))
                            .show_ui(ui, |ui| {
                                for (i, q) in MP3_Q.iter().enumerate() {
                                    ui.selectable_value(&mut self.mp3_q, i, format!("{q} kbps"));
                                }
                            }),
                        Format::Mp4 | Format::Mov => egui::ComboBox::from_id_salt("q4")
                            .selected_text(MP4_Q[self.mp4_q].0)
                            .show_ui(ui, |ui| {
                                for (i, (n, _)) in MP4_Q.iter().enumerate() {
                                    ui.selectable_value(&mut self.mp4_q, i, *n);
                                }
                            }),
                    };
                });
                ui.checkbox(&mut self.playlist, "Download whole playlist if link is a playlist");
                ui.horizontal(|ui| {
                    ui.label("Save to:");
                    let mut text = self.out_dir.to_string_lossy().to_string();
                    let w = (ui.available_width() - 170.0).max(120.0);
                    if ui.add(egui::TextEdit::singleline(&mut text).desired_width(w)).changed() {
                        self.out_dir = PathBuf::from(text);
                        save_out_dir(&self.out_dir);
                    }
                    if ui.button("Browse...").clicked() {
                        let start = if self.out_dir.exists() { self.out_dir.clone() } else { PathBuf::from(".") };
                        if let Some(p) = rfd::FileDialog::new().set_directory(start).pick_folder() {
                            self.out_dir = p;
                            save_out_dir(&self.out_dir);
                        }
                    }
                    if ui.button("Default").clicked() {
                        self.out_dir = default_out_dir();
                        save_out_dir(&self.out_dir);
                    }
                });
            });

            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let urls: Vec<String> = self
                    .urls
                    .lines()
                    .map(str::trim)
                    .filter(|l| !l.is_empty())
                    .map(String::from)
                    .collect();

                if busy {
                    if ui.button("Cancel").clicked() {
                        if let Some(c) = self.child.lock().unwrap().as_mut() {
                            let _ = c.kill();
                        }
                    }
                } else if ui
                    .add_enabled(!setting_up && !urls.is_empty(), egui::Button::new("Download"))
                    .clicked()
                {
                    let job = Job {
                        urls,
                        format: self.format,
                        mp3_kbps: MP3_Q[self.mp3_q],
                        mp4_height: MP4_Q[self.mp4_q].1,
                        playlist: self.playlist,
                        out_dir: self.out_dir.clone(),
                    };
                    let (sh, ch, cx) = (self.shared.clone(), self.child.clone(), ctx.clone());
                    thread::spawn(move || run_job(job, sh, ch, cx));
                }
                if ui.add_enabled(!locked, egui::Button::new("Update engine")).clicked() {
                    let (sh, cx) = (self.shared.clone(), ctx.clone());
                    thread::spawn(move || run_update(sh, cx));
                }
                if ui.button("Open folder").clicked() {
                    open_folder(&self.out_dir);
                }
            });

            ui.add_space(6.0);
            ui.add(egui::ProgressBar::new(progress).show_percentage());
            ui.label(&status);
            ui.separator();
            ui.label("Log:");
            egui::ScrollArea::vertical()
                .stick_to_bottom(true)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    for l in &log {
                        ui.monospace(l);
                    }
                });
        });
    }
}

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([660.0, 560.0])
            .with_min_inner_size([540.0, 440.0]),
        ..Default::default()
    };
    eframe::run_native(
        "TreekGrab",
        options,
        Box::new(|cc| Ok(Box::new(App::new(cc)))),
    )
}
