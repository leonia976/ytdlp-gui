use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager, State, WebviewUrl, WebviewWindowBuilder};
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::process::Command;

#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

struct AppState {
    current_pid: Mutex<Option<u32>>,
    stop_requested: AtomicBool,
}

#[derive(Clone, Serialize)]
struct SniffedStream {
    url: String,
    referer: String,
    stream_type: String,
}

#[derive(Clone, Serialize, Deserialize)]
struct DownloadMetadata {
    url: String,
    title: String,
    thumbnail: String,
    extractor: String,
    uploader: String,
    duration: String,
    format: String,
}

fn get_bin_dir(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app
        .path()
        .app_local_data_dir()
        .map_err(|e| e.to_string())?
        .join("bin");
    if !dir.exists() {
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    }
    Ok(dir)
}
async fn download_file(app: &AppHandle, url: &str, dest: &PathBuf, label: &str) -> Result<(), String> {
    let _ = app.emit("setup-status", format!("Download di {} in corso...", label));
    let response = reqwest::get(url).await.map_err(|e| e.to_string())?;
    if !response.status().is_success() {
        return Err(format!("Errore HTTP {} scaricando {}", response.status(), label));
    }

    let mut file = File::create(dest).map_err(|e| e.to_string())?;
    let mut stream = response.bytes_stream();

    while let Some(chunk) = stream.next().await {
        let data = chunk.map_err(|e| e.to_string())?;
        file.write_all(&data).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn extract_exe_from_zip(zip_path: &PathBuf, target_suffix: &str, dest_exe: &PathBuf) -> Result<(), String> {
    let zip_file = File::open(zip_path).map_err(|e| e.to_string())?;
    let mut archive = zip::ZipArchive::new(zip_file).map_err(|e| e.to_string())?;

    for i in 0..archive.len() {
        let mut file = archive.by_index(i).map_err(|e| e.to_string())?;
        if file.name().ends_with(target_suffix) {
            let mut out_file = File::create(dest_exe).map_err(|e| e.to_string())?;
            io::copy(&mut file, &mut out_file).map_err(|e| e.to_string())?;
            return Ok(());
        }
    }
    Err(format!("File {} non trovato nell'archivio ZIP", target_suffix))
}

fn decode_ytdlp_bytes(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_string(),
        Err(_) => bytes
            .iter()
            .map(|&b| match b {
                0x80 => '€',
                0x85 => '…',
                0x91 => '‘',
                0x92 => '’',
                0x93 => '“',
                0x94 => '”',
                0x96 => '–',
                0x97 => '—',
                _ => b as char,
            })
            .collect(),
    }
}

async fn stream_output<R: AsyncRead + Unpin>(app: AppHandle, mut reader: R) {
    let mut buf = [0u8; 512];
    let mut current_line = Vec::new();

    while let Ok(n) = reader.read(&mut buf).await {
        if n == 0 {
            break;
        }
        for &b in &buf[..n] {
            if b == b'\n' || b == b'\r' {
                if !current_line.is_empty() {
                    let line = decode_ytdlp_bytes(&current_line);
                    let _ = app.emit("download-progress", line);
                    current_line.clear();
                }
            } else {
                current_line.push(b);
            }
        }
    }

    if !current_line.is_empty() {
        let line = decode_ytdlp_bytes(&current_line);
        let _ = app.emit("download-progress", line);
    }
}

async fn fetch_video_metadata(
    ytdlp_path: &PathBuf,
    deno_path: &PathBuf,
    url: &str,
    referer: Option<&str>,
    format_label: &str,
) -> Option<DownloadMetadata> {
    #[cfg(target_os = "windows")]
    const CREATE_NO_WINDOW: u32 = 0x08000000;

    let mut cmd = Command::new(ytdlp_path);
    cmd.env("PYTHONIOENCODING", "utf-8");
    cmd.env("PYTHONUTF8", "1");
    cmd.args([
        "--encoding",
        "utf-8",
        "--no-playlist",
        "--playlist-items",
        "1",
        "--js-runtimes",
        &format!("deno:{}", deno_path.to_string_lossy()),
        "--print",
        "%(title)s|||%(thumbnail)s|||%(extractor_key)s|||%(uploader)s|||%(duration_string)s",
        "--skip-download",
    ]);


    if let Some(r) = referer {
        if !r.is_empty() {
            cmd.args(["--referer", r]);
        }
    }
    cmd.arg(url);

    #[cfg(target_os = "windows")]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let output = cmd.output().await.ok()?;
    if !output.status.success() {
        return None;
    }

    let stdout = decode_ytdlp_bytes(&output.stdout);
    let line = stdout.lines().next()?.trim();
    let parts: Vec<&str> = line.split("|||").collect();
    if parts.len() < 5 {
        return None;
    }

    Some(DownloadMetadata {
        url: url.to_string(),
        title: if parts[0] == "NA" { url.to_string() } else { parts[0].to_string() },
        thumbnail: if parts[1] == "NA" { String::new() } else { parts[1].to_string() },
        extractor: if parts[2] == "NA" { "Web".to_string() } else { parts[2].to_string() },
        uploader: if parts[3] == "NA" { "Sconosciuto".to_string() } else { parts[3].to_string() },
        duration: if parts[4] == "NA" { "--:--".to_string() } else { parts[4].to_string() },
        format: format_label.to_string(),
    })
}

#[tauri::command]
async fn ensure_dependencies(app: AppHandle) -> Result<String, String> {
    let bin_dir = get_bin_dir(&app)?;
    let ytdlp_path = bin_dir.join("yt-dlp.exe");
    let ffmpeg_path = bin_dir.join("ffmpeg.exe");
    let ffprobe_path = bin_dir.join("ffprobe.exe");
    let deno_path = bin_dir.join("deno.exe");
    let atomic_path = bin_dir.join("AtomicParsley.exe");

    if !ytdlp_path.exists() {
        let url = "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp.exe";
        download_file(&app, url, &ytdlp_path, "yt-dlp.exe").await?;
    }

    if !deno_path.exists() {
        let zip_path = bin_dir.join("deno.zip");
        let url = "https://github.com/denoland/deno/releases/latest/download/deno-x86_64-pc-windows-msvc.zip";
        download_file(&app, url, &zip_path, "Deno JS Runtime").await?;
        let _ = app.emit("setup-status", "Estrazione di deno.exe...");
        extract_exe_from_zip(&zip_path, "deno.exe", &deno_path)?;
        let _ = fs::remove_file(zip_path);
    }

    if !atomic_path.exists() {
        let zip_path = bin_dir.join("atomicparsley.zip");
        let url = "https://github.com/wez/atomicparsley/releases/latest/download/AtomicParsleyWindows.zip";
        download_file(&app, url, &zip_path, "AtomicParsley").await?;
        let _ = app.emit("setup-status", "Estrazione di AtomicParsley.exe...");
        extract_exe_from_zip(&zip_path, "AtomicParsley.exe", &atomic_path)?;
        let _ = fs::remove_file(zip_path);
    }

    if !ffmpeg_path.exists() || !ffprobe_path.exists() {
        let zip_path = bin_dir.join("ffmpeg.zip");
        let url = "https://github.com/BtbN/FFmpeg-Builds/releases/download/latest/ffmpeg-master-latest-win64-gpl.zip";
        download_file(&app, url, &zip_path, "FFmpeg e FFprobe").await?;
        let _ = app.emit("setup-status", "Estrazione di ffmpeg.exe e ffprobe.exe...");
        extract_exe_from_zip(&zip_path, "bin/ffmpeg.exe", &ffmpeg_path)?;
        extract_exe_from_zip(&zip_path, "bin/ffprobe.exe", &ffprobe_path)?;
        let _ = fs::remove_file(zip_path);
    }

    let _ = app.emit("setup-status", "Pronto! Controllo aggiornamenti...");
    Ok("Dipendenze pronte".into())
}

#[tauri::command]
async fn auto_update_tools(app: AppHandle) -> Result<String, String> {
    let bin_dir = get_bin_dir(&app)?;
    let ytdlp_path = bin_dir.join("yt-dlp.exe");
    let deno_path = bin_dir.join("deno.exe");

    #[cfg(target_os = "windows")]
    const CREATE_NO_WINDOW: u32 = 0x08000000;

    if ytdlp_path.exists() {
        let _ = app.emit("setup-status", "Pronto • Verifica aggiornamenti yt-dlp...");
        let mut cmd = Command::new(&ytdlp_path);
        cmd.arg("-U");
        #[cfg(target_os = "windows")]
        cmd.creation_flags(CREATE_NO_WINDOW);
        let _ = cmd.output().await;
    }

    if deno_path.exists() {
        let _ = app.emit("setup-status", "Pronto • Verifica aggiornamenti Deno...");
        let mut cmd = Command::new(&deno_path);
        cmd.arg("upgrade");
        #[cfg(target_os = "windows")]
        cmd.creation_flags(CREATE_NO_WINDOW);
        let _ = cmd.output().await;
    }

    let _ = app.emit("setup-status", "Tutti i componenti sono aggiornati e pronti!");
    Ok("Aggiornamento completato".into())
}
#[tauri::command]
async fn start_download(
    app: AppHandle,
    state: State<'_, AppState>,
    urls: Vec<String>,
    format: String,
    quality: String,
    audio_bitrate: String,
    prefer_italian: bool,
    custom_dir: String,
) -> Result<String, String> {
    if urls.is_empty() {
        return Err("Nessun link valido inserito.".into());
    }

    state.stop_requested.store(false, Ordering::SeqCst);

    let bin_dir = get_bin_dir(&app)?;
    let ytdlp_path = bin_dir.join("yt-dlp.exe");
    let deno_path = bin_dir.join("deno.exe");
    let download_dir = if custom_dir.trim().is_empty() {
        app.path().download_dir().map_err(|e| e.to_string())?
    } else {
        PathBuf::from(custom_dir.trim())
    };
    let total_urls = urls.len();

    for (idx, raw_entry) in urls.iter().enumerate() {
        if state.stop_requested.load(Ordering::SeqCst) {
            return Err("Download interrotto dall'utente.".into());
        }

        let (url, referer) = match raw_entry.split_once('|') {
            Some((u, r)) => (u.trim().to_string(), Some(r.trim().to_string())),
            None => (raw_entry.trim().to_string(), None),
        };

        let _ = app.emit(
            "download-progress",
            format!("[QUEUE]|{}|{}|{}", idx + 1, total_urls, url),
        );

        // Recupera i metadati del video per la scheda History
        let meta = fetch_video_metadata(
            &ytdlp_path,
            &deno_path,
            &url,
            referer.as_deref(),
            &format,
        )
        .await;

        let mut args = vec![
            "--encoding".to_string(),
            "utf-8".to_string(),
            "--newline".to_string(),
            "--progress".to_string(),
            "--progress-template".to_string(),
            "download:[PROGRESS]|%(progress._percent_str)s|%(progress._speed_str)s|%(progress._eta_str)s".to_string(),
            "--no-playlist".to_string(),
            "--playlist-items".to_string(),
            "1".to_string(),
            "--windows-filenames".to_string(),
            "-o".to_string(),
            "%(title)s.%(ext)s".to_string(),
            "--ffmpeg-location".to_string(),
            bin_dir.to_string_lossy().to_string(),
            "--js-runtimes".to_string(),
            format!("deno:{}", deno_path.to_string_lossy()),
            "--embed-thumbnail".to_string(),
            "--embed-metadata".to_string(),
            "-P".to_string(),
            download_dir.to_string_lossy().to_string(),
        ];


        let is_compatible = format.starts_with("mp4_compat");

        let format_selector = match quality.as_str() {
            "1080" => "bestvideo[height<=1080]+bestaudio/best[height<=1080]",
            "720" => "bestvideo[height<=720]+bestaudio/best[height<=720]",
            "480" => "bestvideo[height<=480]+bestaudio/best[height<=480]",
            _ => "bestvideo+bestaudio/best",
        };

        let sort_order = match (prefer_italian, is_compatible) {
            (true, true) => "lang:it,res,vext:mp4,aext:m4a",
            (true, false) => "lang:it,res",
            (false, true) => "res,vext:mp4,aext:m4a",
            (false, false) => "res",
        };

        match format.as_str() {
            "mp3" | "m4a" | "flac" | "opus" => {
                if prefer_italian {
                    args.extend(["-S".to_string(), "lang:it".to_string()]);
                }
                args.extend([
                    "-x".to_string(),
                    "--audio-format".to_string(),
                    format.clone(),
                    "--audio-quality".to_string(),
                    audio_bitrate.clone(),
                ]);
            }
            "mp4_plus_mp3" | "mp4_compat_plus_mp3" => {
                let ffmpeg_exe = bin_dir.join("ffmpeg.exe");
                args.extend([
                    "-f".to_string(),
                    format_selector.to_string(),
                    "-S".to_string(),
                    sort_order.to_string(),
                    "--merge-output-format".to_string(),
                    "mp4".to_string(),
                    "--exec".to_string(),
                    format!(
                        "after_move:\"{}\" -y -i %(filepath)q -vn -ab {} -ar 44100 \"%(filepath.:-4)s.mp3\"",
                        ffmpeg_exe.to_string_lossy(),
                        audio_bitrate.to_lowercase()
                    ),
                ]);
            }
            _ => {
                args.extend([
                    "-f".to_string(),
                    format_selector.to_string(),
                    "-S".to_string(),
                    sort_order.to_string(),
                    "--merge-output-format".to_string(),
                    "mp4".to_string(),
                ]);
            }
        }

        if let Some(ref_url) = referer {
            if !ref_url.is_empty() {
                args.extend(["--referer".to_string(), ref_url]);
            }
        }

        args.push(url.clone());

        #[cfg(target_os = "windows")]
        const CREATE_NO_WINDOW: u32 = 0x08000000;

        let mut cmd = Command::new(&ytdlp_path);
        if let Ok(current_path) = std::env::var("PATH") {
            cmd.env("PATH", format!("{};{}", bin_dir.to_string_lossy(), current_path));
        }
        cmd.env("PYTHONUNBUFFERED", "1");
		cmd.env("PYTHONIOENCODING", "utf-8");
        cmd.env("PYTHONUTF8", "1");
        cmd.args(&args).stdout(Stdio::piped()).stderr(Stdio::piped());

        #[cfg(target_os = "windows")]
        cmd.creation_flags(CREATE_NO_WINDOW);

        let mut child = cmd.spawn().map_err(|e| format!("Errore avvio yt-dlp: {}", e))?;

        if let Some(pid) = child.id() {
            *state.current_pid.lock().unwrap() = Some(pid);
        }

        let stdout = child.stdout.take().ok_or("Errore stdout")?;
        let stderr = child.stderr.take().ok_or("Errore stderr")?;

        let app_out = app.clone();
        let out_task = tokio::spawn(async move {
            stream_output(app_out, stdout).await;
        });

        let app_err = app.clone();
        let err_task = tokio::spawn(async move {
            stream_output(app_err, stderr).await;
        });

        let status = child.wait().await.map_err(|e| e.to_string())?;
        let _ = tokio::join!(out_task, err_task);
        *state.current_pid.lock().unwrap() = None;

        if state.stop_requested.load(Ordering::SeqCst) {
            return Err("Download interrotto dall'utente.".into());
        }

        if status.success() {
            let item_meta = meta.unwrap_or(DownloadMetadata {
                url: url.clone(),
                title: url.clone(),
                thumbnail: String::new(),
                extractor: "Web".to_string(),
                uploader: "Sconosciuto".to_string(),
                duration: "--:--".to_string(),
                format: format.clone(),
            });
            let _ = app.emit("download-completed-item", item_meta);
        } else {
            let _ = app.emit(
                "download-progress",
                format!(
                    "[AVVISO] Errore sul link {}/{}, passo al successivo...",
                    idx + 1,
                    total_urls
                ),
            );
        }
    }

    Ok(format!(
        "Completati {} link nella cartella di destinazione!",
        total_urls
    ))
}
#[tauri::command]
async fn stop_download(state: State<'_, AppState>) -> Result<(), String> {
    state.stop_requested.store(true, Ordering::SeqCst);
    let pid = state.current_pid.lock().unwrap().take();
    if let Some(pid) = pid {
        #[cfg(target_os = "windows")]
        {
            const CREATE_NO_WINDOW: u32 = 0x08000000;
            let _ = std::process::Command::new("taskkill")
                .args(["/F", "/T", "/PID", &pid.to_string()])
                .creation_flags(CREATE_NO_WINDOW)
                .output();
        }
    }
    Ok(())
}

#[tauri::command]
async fn get_default_download_dir(app: AppHandle) -> Result<String, String> {
    let dir = app.path().download_dir().map_err(|e| e.to_string())?;
    Ok(dir.to_string_lossy().replace("/", "\\"))
}

#[tauri::command]
async fn open_download_dir(app: AppHandle, custom_dir: String) -> Result<(), String> {
    let target = if custom_dir.trim().is_empty() {
        app.path().download_dir().map_err(|e| e.to_string())?
    } else {
        PathBuf::from(custom_dir.trim())
    };
    let path_str = target.to_string_lossy().replace("/", "\\");

    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("explorer.exe")
            .arg(&path_str)
            .spawn()
            .map_err(|e| format!("Impossibile aprire la cartella: {}", e))?;
    }
    Ok(())
}

#[tauri::command]
async fn open_sniffer(app: AppHandle, target_url: String) -> Result<(), String> {
    if let Some(existing) = app.get_webview_window("sniffer") {
        let _ = existing.close();
    }

    let parsed_url: url::Url = target_url
        .parse()
        .map_err(|_| "URL non valido per lo sniffer (includi https://)".to_string())?;

    let sniffer_window = WebviewWindowBuilder::new(&app, "sniffer", WebviewUrl::External(parsed_url))
        .visible(false)
        .build()
        .map_err(|e| format!("Errore avvio browser sniffer: {}", e))?;

    #[cfg(target_os = "windows")]
    {
        let app_handle = app.clone();
        let _ = sniffer_window.with_webview(move |webview| {
            use webview2_com::Microsoft::Web::WebView2::Win32::*;
            use webview2_com::WebResourceRequestedEventHandler;
            use windows_core::{Interface, PCWSTR, PWSTR};

            unsafe {
                let core = webview.controller().CoreWebView2().unwrap();

                if let Ok(core8) = core.cast::<ICoreWebView2_8>() {
                    let _ = core8.SetIsMuted(true);
                }

                let filter: Vec<u16> = "*\0".encode_utf16().collect();
                let _ = core.AddWebResourceRequestedFilter(
                    PCWSTR(filter.as_ptr()),
                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
                );

                let mut token = 0i64;
                let handler = WebResourceRequestedEventHandler::create(Box::new(
                    move |_, args| {
                        if let Some(args) = args {
                            if let Ok(req) = args.Request() {
                                let mut uri_pwstr = PWSTR::null();
                                if req.Uri(&mut uri_pwstr).is_ok() && !uri_pwstr.is_null() {
                                    let req_url = uri_pwstr.to_string().unwrap_or_default();
                                    let lower = req_url.to_lowercase();

                                    let stream_type = if lower.contains(".m3u8") {
                                        Some("HLS (.m3u8)")
                                    } else if lower.contains(".mpd") {
                                        Some("DASH (.mpd)")
                                    } else if lower.contains(".mp4") && !lower.contains("init.mp4") {
                                        Some("MP4")
                                    } else if lower.contains(".webm") {
                                        Some("WebM")
                                    } else {
                                        None
                                    };

                                    if let Some(stype) = stream_type {
                                        let mut referer = String::new();
                                        if let Ok(headers) = req.Headers() {
                                            let ref_name: Vec<u16> = "Referer\0".encode_utf16().collect();
                                            let mut ref_val = PWSTR::null();
                                            if headers.GetHeader(PCWSTR(ref_name.as_ptr()), &mut ref_val).is_ok()
                                                && !ref_val.is_null()
                                            {
                                                referer = ref_val.to_string().unwrap_or_default();
                                            }
                                        }

                                        let _ = app_handle.emit(
                                            "stream-sniffed",
                                            SniffedStream {
                                                url: req_url,
                                                referer,
                                                stream_type: stype.to_string(),
                                            },
                                        );
                                    }
                                }
                            }
                        }
                        Ok(())
                    },
                ));

                let _ = core.add_WebResourceRequested(&handler, &mut token);
            }
        });
    }

    let app_cleanup = app.clone();
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_secs(20)).await;
        if let Some(win) = app_cleanup.get_webview_window("sniffer") {
            let _ = win.close();
        }
    });

    Ok(())
}
#[tauri::command]
async fn pick_folder() -> Result<Option<String>, String> {
    let folder = rfd::AsyncFileDialog::new()
        .set_title("Seleziona la cartella di destinazione")
        .pick_folder()
        .await;

    Ok(folder.map(|f| f.path().to_string_lossy().to_string()))
}


#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .manage(AppState {
            current_pid: Mutex::new(None),
            stop_requested: AtomicBool::new(false),
        })
        .invoke_handler(tauri::generate_handler![
            ensure_dependencies,
            auto_update_tools,
            start_download,
            stop_download,
            open_download_dir,
            get_default_download_dir,
            open_sniffer,
            pick_folder
        ])
        .run(tauri::generate_context!())
        .expect("errore durante l'avvio di tauri");
}
