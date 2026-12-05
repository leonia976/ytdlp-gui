# yt-dlp GUI 

Interfaccia grafica desktop moderna (tema **Carbon Dark / Terminal**) costruita con **Rust**, **Tauri v2** e **Svelte 5 + TypeScript** per scaricare video e audio tramite [yt-dlp](https://github.com/yt-dlp/yt-dlp)

---

## 📸 Screenshot
<img width="1028" height="862" alt="Screenshot_2" src="https://github.com/user-attachments/assets/c4074a9d-2dd2-409c-8a98-3850de900e1e" />
<img width="1024" height="862" alt="Screenshot_3" src="https://github.com/user-attachments/assets/80535299-70d0-45eb-8c56-d8085698fcad" />


## Caratteristiche principali

- **Setup e aggiornamento automatico**: al primo avvio scarica ed estrae automaticamente `yt-dlp.exe`, `ffmpeg.exe`, `ffprobe.exe`, `deno.exe` e `AtomicParsley.exe` in `%LOCALAPPDATA%\com.al.ytdlp-gui\bin`. Ad ogni apertura aggiorna silenziosamente in background `yt-dlp` e `deno`.
- **Browser Sniffer invisibile integrato**: inserisci l'URL di una pagina web per intercettare in background (tramite API native **WebView2**) flussi video `.m3u8` (HLS), `.mpd` (DASH), `.mp4` e `.webm` catturando automaticamente anche l'header `Referer`.
- **Interfaccia a 5 schede (`Download` | `Queue` | `History` | `Settings` | `About`)**:
  - **Download**: gestione multilink (un URL per riga), barre di avanzamento (coda e file corrente) e console log in tempo reale.
  - **Queue**: visualizzazione ordinata dei link in coda con stato di avanzamento live.
  - **History**: cronologia persistente dei download completati con **anteprima miniatura (thumbnail)**, **badge della piattaforma**, **canale**, **durata**, **orario** e pulsante per riaggiungere subito il link in coda.
  - **Settings**: selettore grafico nativo (`rfd`) per scegliere una cartella di destinazione personalizzata, qualità audio MP3 (`128k` / `192k` / `320k`), preferenza automatica per la traccia audio in **Italiano** (con fallback all'originale) e aggiornamento manuale dei binari.
- **Gestione intelligente Playlist**: se incolli il link di una playlist, scarica automaticamente solo il primo video senza scaricare l'intera lista.
- **Formati flessibili**:
  - **MP4 Compatibile (H.264 / AAC)** fino a 1080p reali (compatibile con TV, iPhone, Windows Media Player ed editor video).
  - **MP4 Alta Qualità** (fino a 4K / AV1 / VP9).
  - **Video + Audio separato** (salva contemporaneamente il file MP4 e la traccia MP3).
  - **Solo Audio** (`MP3`, `M4A`, `Opus`, `FLAC`) con copertina e metadati incorporati.
- **Codifica UTF-8 nativa**: supporto completo per caratteri accentati (`è`, `à`, `é`, `ò`, `ù`) nei titoli e nei log su Windows.

---

## Prerequisiti di sistema (Windows)

```powershell
# 1. Installa Rust (Cargo)
winget install --id Rustlang.Rustup

# 2. Installa Node.js (LTS)
winget install --id OpenJS.NodeJS.LTS

# 3. Installa Visual Studio C++ Build Tools (richiesto dal linker Rust su Windows)
winget install Microsoft.VisualStudio.2022.BuildTools --override "--quiet --wait --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
```

Dopo l'installazione, **chiudi e riapri PowerShell** per aggiornare le variabili d'ambiente, poi installa `pnpm`:

```powershell
npm install -g pnpm
```

---

## Installazione, Sviluppo e Build

Apri il terminale nella cartella principale del progetto (`ytdlp-gui`) ed esegui:

### 1. Installa le dipendenze frontend
```powershell
pnpm install
```

### 2. Avvia in modalità sviluppo
```powershell
pnpm tauri dev
```

### 3. Compila l'eseguibile finale (`.exe`)
```powershell
pnpm tauri build
```
Al termine della compilazione troverai:
- **Eseguibile standalone**: `src-tauri\target\release\ytdlp-gui.exe`
- **Installer Windows**: `src-tauri\target\release\bundle\nsis\` e `bundle\msi\`

---

## Stack Tecnologico
- **Frontend**: Svelte 5 (Runes), TypeScript, Vite, `@tauri-apps/api`
- **Backend (Rust)**: `tauri` (v2), `tokio`, `reqwest` (rustls), `futures-util`, `zip`, `url`, `rfd`, `webview2-com`, `windows-core`


## Cambio icona
1. Aggiungi la tua icona, rinominala in `app-icon.png` e copiala nella root del progetto.
2. Genera tutte le icone necessarie eseguendo dal terminale:

```powershell
pnpm tauri icon app-icon.png
```

## 📥 Download
Puoi scaricare l'ultima versione pronta all'uso senza dover compilare il codice:

1. Vai nella sezione [**Releases**](https://github.com/leonia976/ytdlp-gui/releases).
2. Scarica il file di installazione adatto al tuo sistema operativo (es. `.exe` o `.msi` per Windows).
3. Avvia il programma.

> [!TIP]
> **Windows SmartScreen / macOS:** Essendo un progetto indipendente non firmato digitalmente, il sistema operativo potrebbe mostrare un avviso di sicurezza al primo avvio. Clicca su *"Ulteriori informazioni"* -> *"Esegui comunque"* per procedere.


## ⚠️ Disclaimer

Questo progetto è stato sviluppato **esclusivamente a scopo didattico e dimostrativo**. 

- L'autore non promuove né incoraggia il download di materiale protetto da copyright.
- L'utente è l'unico responsabile dell'uso di questo software e deve assicurarsi di rispettare i **Termini di Servizio** delle piattaforme di origine e le leggi vigenti sul diritto d'autore.
- Il software viene fornito *"così com'è"*, senza alcuna garanzia.
