<script lang="ts">
  import { onMount, tick } from 'svelte';
  import { invoke } from '@tauri-apps/api/core';
  import { listen } from '@tauri-apps/api/event';

  interface SniffedStream {
    url: string;
    referer: string;
    stream_type: string;
  }

  interface HistoryItem {
    id: string;
    url: string;
    title: string;
    thumbnail: string;
    extractor: string;
    uploader: string;
    duration: string;
    format: string;
    timestamp: string;
  }

  type TabName = 'Download' | 'Coda' | 'Cronologia' | 'Impostazioni' | 'Info';
  let activeTab = $state<TabName>('download');

  let rawUrls = $state('');
  let format = $state('mp4_compat');
  let quality = $state('best');

  // Impostazioni (salvate in localStorage)
  let audioBitrate = $state('192K');
  let preferItalian = $state(true);
  let customDir = $state('');
  let defaultDir = $state('');

  // Sniffer
  let snifferUrl = $state('');
  let sniffedStreams = $state<SniffedStream[]>([]);

  // Cronologia
  let historyItems = $state<HistoryItem[]>([]);

  // Stato download
  let isReady = $state(false);
  let isDownloading = $state(false);
  let setupMessage = $state('Controllo componenti...');
  let filePercent = $state(0);
  let speedInfo = $state('');
  let queueCurrent = $state(0);
  let queueTotal = $state(0);

  let logs = $state<string[]>([]);
  let logContainer: HTMLDivElement | undefined = $state();

  let parsedUrls = $derived(
    rawUrls
      .split(/\r?\n/)
      .map((u) => u.trim())
      .filter((u) => u.length > 0)
  );
  async function handlePickFolder() {
    try {
      const selected = await invoke<string | null>('pick_folder');
      if (selected) {
        customDir = selected;
        saveSettings();
      }
    } catch (err) {
      await appendLog(`✗ Errore selezione cartella: ${err}`);
    }
  }

  function handleResetFolder() {
    customDir = '';
    saveSettings();
  }

  function saveHistory() {
    try {
      localStorage.setItem('ytdlp_history', JSON.stringify(historyItems));
    } catch {}
  }

  function saveSettings() {
    try {
      localStorage.setItem(
        'ytdlp_settings',
        JSON.stringify({ audioBitrate, preferItalian, customDir })
      );
    } catch {}
  }
  async function appendLog(line: string) {
    logs = [...logs.slice(-100), line];
    await tick();
    if (logContainer) {
      logContainer.scrollTop = logContainer.scrollHeight;
    }
  }

  async function handleOpenFolder() {
    try {
      await invoke('open_download_dir', { customDir });
    } catch (err) {
      await appendLog(`✗ Errore apertura cartella: ${err}`);
    }
  }

  async function handleOpenSniffer() {
    let target = snifferUrl.trim();
    if (!target) return;
    if (!target.startsWith('http://') && !target.startsWith('https://')) {
      target = 'https://' + target;
    }
    sniffedStreams = [];
    try {
      await invoke('open_sniffer', { targetUrl: target });
    } catch (err) {
      await appendLog(`✗ ${err}`);
    }
  }

  function addSniffedToQueue(stream: SniffedStream) {
    const entry = stream.referer ? `${stream.url}|${stream.referer}` : stream.url;
    rawUrls = rawUrls.trim() ? `${rawUrls.trim()}\n${entry}` : entry;
  }

  function clearHistory() {
    historyItems = [];
    saveHistory();
  }

  function redownloadFromHistory(url: string) {
    rawUrls = rawUrls.trim() ? `${rawUrls.trim()}\n${url}` : url;
    activeTab = 'download';
  }

  onMount(() => {
    // Carica cronologia e impostazioni salvate
    try {
      const savedHist = localStorage.getItem('ytdlp_history');
      if (savedHist) historyItems = JSON.parse(savedHist);

      const savedSet = localStorage.getItem('ytdlp_settings');
      if (savedSet) {
        const parsed = JSON.parse(savedSet);
        if (parsed.audioBitrate) audioBitrate = parsed.audioBitrate;
        if (typeof parsed.preferItalian === 'boolean') preferItalian = parsed.preferItalian;
        if (typeof parsed.customDir === 'string') customDir = parsed.customDir;
      }
    } catch {}

    let unlistenSetup: () => void;
    let unlistenProgress: () => void;
    let unlistenSniffer: () => void;
    let unlistenCompleted: () => void;

    (async () => {
      try {
        defaultDir = await invoke<string>('get_default_download_dir');
      } catch {}

      unlistenSetup = await listen<string>('setup-status', (event) => {
        setupMessage = event.payload;
      });

      unlistenSniffer = await listen<SniffedStream>('stream-sniffed', (event) => {
        const item = event.payload;
        if (!sniffedStreams.some((s) => s.url === item.url)) {
          sniffedStreams = [item, ...sniffedStreams];
        }
      });

      unlistenCompleted = await listen<Omit<HistoryItem, 'id' | 'timestamp'>>(
        'download-completed-item',
        (event) => {
          const now = new Date().toLocaleTimeString('it-IT', {
            hour: '2-digit',
            minute: '2-digit'
          });
          const newItem: HistoryItem = {
            ...event.payload,
            id: crypto.randomUUID(),
            timestamp: `Oggi, ${now}`
          };
          historyItems = [newItem, ...historyItems];
          saveHistory();
        }
      );

      unlistenProgress = await listen<string>('download-progress', (event) => {
        const line = event.payload.trim();
        if (!line) return;

        if (line.startsWith('[QUEUE]|')) {
          const parts = line.split('|');
          queueCurrent = parseInt(parts[1] || '0', 10);
          queueTotal = parseInt(parts[2] || '0', 10);
          filePercent = 0;
          speedInfo = '';
          appendLog(`=== Link ${queueCurrent} di ${queueTotal}: ${parts[3]} ===`);
          return;
        }

        if (line.includes('[PROGRESS]|')) {
          const idx = line.indexOf('[PROGRESS]|');
          const parts = line.slice(idx).split('|');
          const pctStr = parts[1]?.replace('%', '').trim();
          const speed = parts[2]?.trim() || '';
          const eta = parts[3]?.trim() || '';

          const parsed = parseFloat(pctStr);
          if (!isNaN(parsed)) {
            filePercent = parsed;
          }
          if (speed && speed !== 'NA') {
            speedInfo = `${speed} • ETA: ${eta}`;
          }
          return;
        }

        const fallbackPct = line.match(/(\d+(?:\.\d+)?)%/);
        if (fallbackPct) {
          filePercent = parseFloat(fallbackPct[1]);
        }

        appendLog(line);
      });

      try {
        await invoke('ensure_dependencies');
        isReady = true;
        invoke('auto_update_tools').catch(console.error);
      } catch (err) {
        setupMessage = `Errore configurazione: ${err}`;
      }
    })();

    return () => {
      if (unlistenSetup) unlistenSetup();
      if (unlistenProgress) unlistenProgress();
      if (unlistenSniffer) unlistenSniffer();
      if (unlistenCompleted) unlistenCompleted();
    };
  });

  async function handleDownload() {
    if (parsedUrls.length === 0 || !isReady || isDownloading) return;
    isDownloading = true;
    filePercent = 0;
    queueCurrent = 0;
    queueTotal = parsedUrls.length;
    speedInfo = '';
    logs = [`Avvio coda di ${parsedUrls.length} link...`];

    try {
      const res = await invoke<string>('start_download', {
        urls: parsedUrls,
        format,
        quality,
        audioBitrate,
        preferItalian,
        customDir
      });
      await appendLog(`✓ ${res}`);
      filePercent = 100;
      queueCurrent = queueTotal;
    } catch (err) {
      await appendLog(`✗ ${err}`);
    } finally {
      isDownloading = false;
    }
  }

  async function handleStop() {
    if (!isDownloading) return;
    await appendLog('Interruzione coda in corso...');
    await invoke('stop_download');
  }
</script>
<main class="container">
  <div class="top-header">
    <h1>yt-dlp GUI <span class="author">by you</span></h1>
    <div class="status-pill" class:ready={isReady}>{setupMessage}</div>
  </div>

  <!-- Barra di navigazione a schede -->
  <nav class="tabs-nav">
    <button
      type="button"
      class="tab-btn"
      class:active={activeTab === 'download'}
      onclick={() => (activeTab = 'download')}
    >
      Download
    </button>

    <button
      type="button"
      class="tab-btn"
      class:active={activeTab === 'queue'}
      onclick={() => (activeTab = 'queue')}
    >
      Coda
      {#if parsedUrls.length > 0}
        <span class="tab-badge">{parsedUrls.length}</span>
      {/if}
    </button>

    <button
      type="button"
      class="tab-btn"
      class:active={activeTab === 'history'}
      onclick={() => (activeTab = 'history')}
    >
      Cronologia
      {#if historyItems.length > 0}
        <span class="tab-badge">{historyItems.length}</span>
      {/if}
    </button>

    <button
      type="button"
      class="tab-btn"
      class:active={activeTab === 'settings'}
      onclick={() => (activeTab = 'settings')}
    >
      Settaggi
    </button>

    <button
      type="button"
      class="tab-btn"
      class:active={activeTab === 'about'}
      onclick={() => (activeTab = 'about')}
    >
      Info
    </button>
  </nav>

  <!-- TAB 1: DOWNLOAD -->
  {#if activeTab === 'download'}
    <div class="sniffer-bar">
      <input
        type="text"
        bind:value={snifferUrl}
        placeholder="URL pagina web da analizzare con Sniffer in background..."
        onkeydown={(e) => e.key === 'Enter' && handleOpenSniffer()}
      />
      <button type="button" class="btn-sniffer" onclick={handleOpenSniffer}>
        Sniff
      </button>
    </div>

    {#if sniffedStreams.length > 0}
      <div class="sniffed-panel">
        <div class="sniffed-header">
          <span>Flussi rilevati ({sniffedStreams.length}) — clicca per aggiungere:</span>
          <button type="button" class="btn-clear-small" onclick={() => (sniffedStreams = [])}>
            Pulisci
          </button>
        </div>
        <div class="sniffed-list">
          {#each sniffedStreams as stream}
            <button type="button" class="sniffed-item" onclick={() => addSniffedToQueue(stream)}>
              <span class="badge-type">{stream.stream_type}</span>
              <span class="stream-url">{stream.url}</span>
            </button>
          {/each}
        </div>
      </div>
    {/if}

    <div class="textarea-wrapper">
      <textarea
        bind:value={rawUrls}
        rows="4"
        placeholder="Incolla uno o più link (uno per riga)..."
        disabled={!isReady || isDownloading}
      ></textarea>
      <div class="link-counter">
        {parsedUrls.length === 1 ? '1 link pronto' : `${parsedUrls.length} link pronti`}
      </div>
    </div>

    <div class="controls-row">
      <select bind:value={format} disabled={!isReady || isDownloading}>
        <optgroup label="Video Compatibile (H.264 / AAC)">
          <option value="mp4_compat">MP4 Compatibile</option>
          <option value="mp4_compat_plus_mp3">MP4 Compatibile + MP3 a parte</option>
        </optgroup>
        <optgroup label="Video Massima Qualità">
          <option value="mp4">MP4 Alta Qualità</option>
          <option value="mp4_plus_mp3">MP4 Alta Qualità + MP3 a parte</option>
        </optgroup>
        <optgroup label="Solo Audio">
          <option value="mp3">Audio MP3 ({audioBitrate})</option>
          <option value="m4a">Audio M4A (AAC originale)</option>
          <option value="opus">Audio Opus (Nativo)</option>
          <option value="flac">Audio FLAC (Lossless)</option>
        </optgroup>
      </select>

      {#if format.startsWith('mp4')}
        <select bind:value={quality} disabled={!isReady || isDownloading}>
          <option value="best">Migliore</option>
          <option value="1080">1080p</option>
          <option value="720">720p</option>
          <option value="480">480p</option>
        </select>
      {/if}

      <div class="action-buttons">
        <button type="button" class="btn-folder" onclick={handleOpenFolder}>
          Cartella
        </button>

        {#if !isDownloading}
          <button
            class="btn-start"
            onclick={handleDownload}
            disabled={!isReady || parsedUrls.length === 0}
          >
            Scarica {parsedUrls.length > 1 ? `(${parsedUrls.length})` : ''}
          </button>
        {:else}
          <button class="btn-stop" onclick={handleStop}>
            Stop
          </button>
        {/if}
      </div>
    </div>

    {#if isDownloading || logs.length > 0}
      <div class="progress-box">
        {#if queueTotal > 1}
          <div class="bar-section">
            <div class="bar-header">
              <span>Coda Multilink</span>
              <strong>Link {queueCurrent} di {queueTotal}</strong>
            </div>
            <progress class="queue-progress" value={queueCurrent} max={queueTotal}></progress>
          </div>
        {/if}

        <div class="bar-section">
          <div class="bar-header">
            <span>File corrente: <strong>{filePercent.toFixed(1)}%</strong></span>
            <span class="speed">{speedInfo}</span>
          </div>
          <progress value={filePercent} max="100"></progress>
        </div>

        <div class="log-terminal" bind:this={logContainer}>
          {#each logs as line}
            <div class="log-line">{line}</div>
          {/each}
        </div>
      </div>
    {/if}
  {/if}

  <!-- TAB 2: QUEUE -->
  {#if activeTab === 'queue'}
    <div class="section-header">
      <span>{parsedUrls.length} link in coda</span>
      {#if parsedUrls.length > 0 && !isDownloading}
        <button type="button" class="btn-link-action" onclick={() => (rawUrls = '')}>
          Cancella coda 
        </button>
      {/if}
    </div>

    {#if parsedUrls.length === 0}
      <div class="empty-state">Nessun link in coda. Aggiungi degli URL nella scheda Download.</div>
    {:else}
      <div class="cards-list">
        {#each parsedUrls as item, index}
          <div class="queue-card" class:active-item={isDownloading && queueCurrent === index + 1}>
            <span class="queue-num">#{index + 1}</span>
            <span class="queue-url">{item.split('|')[0]}</span>
            {#if isDownloading && queueCurrent === index + 1}
              <span class="badge-live">{filePercent.toFixed(0)}%</span>
            {/if}
          </div>
        {/each}
      </div>
    {/if}
  {/if}
  <!-- TAB 3: HISTORY -->
  {#if activeTab === 'history'}
    <div class="section-header">
      <span>{historyItems.length} {historyItems.length === 1 ? 'item' : 'elementi'}</span>
      {#if historyItems.length > 0}
        <button type="button" class="btn-link-action" onclick={clearHistory}>
          Cancella tutto
        </button>
      {/if}
    </div>

    {#if historyItems.length === 0}
      <div class="empty-state">Nessun download completato nella cronologia.</div>
    {:else}
      <div class="cards-list">
        {#each historyItems as item (item.id)}
          <div class="history-card">
            {#if item.thumbnail}
              <img src={item.thumbnail} alt="" class="thumb" />
            {:else}
              <div class="thumb-placeholder">MEDIA</div>
            {/if}

            <div class="history-info">
              <div class="history-title" title={item.title}>{item.title}</div>
              <div class="history-meta">
                <span class="platform-badge">{item.extractor}</span>
                <span>• {item.uploader}</span>
                <span>• {item.duration}</span>
                <span>• {item.timestamp}</span>
              </div>
            </div>

            <button
              type="button"
              class="btn-requeue"
              title="Aggiungi di nuovo alla coda"
              onclick={() => redownloadFromHistory(item.url)}
            >
              + Coda
            </button>
          </div>
        {/each}
      </div>
    {/if}
  {/if}

  <!-- TAB 4: SETTINGS -->
  {#if activeTab === 'settings'}
    <div class="settings-panel">
      <div class="setting-row">
        <label for="dir-input">Cartella di destinazione (lascia vuoto per Download predefinita):</label>
        <div class="dir-picker-group">
          <input
            id="dir-input"
            type="text"
            bind:value={customDir}
            placeholder={defaultDir || 'Cartella Download predefinita'}
            onchange={saveSettings}
          />
          <button type="button" class="btn-folder" onclick={handlePickFolder}>
            Sfoglia...
          </button>
          {#if customDir}
            <button type="button" class="btn-clear-small" onclick={handleResetFolder}>
              Reset
            </button>
          {/if}
        </div>
      </div>


      <div class="setting-row">
        <label for="bitrate-select">Qualità Audio MP3:</label>
        <select id="bitrate-select" bind:value={audioBitrate} onchange={saveSettings}>
          <option value="128K">128 kbps</option>
          <option value="192K">192 kbps (Consigliato)</option>
          <option value="320K">320 kbps (Massima)</option>
        </select>
      </div>

      <label class="checkbox-setting">
        <input type="checkbox" bind:checked={preferItalian} onchange={saveSettings} />
        Preferisci traccia audio in Italiano (se disponibile, altrimenti originale)
      </label>

      <div class="setting-actions">
        <button
          type="button"
          class="btn-folder"
          onclick={() => invoke('auto_update_tools')}
        >
          Verifica aggiornamenti yt-dlp & Deno ora
        </button>
      </div>
    </div>
  {/if}

  <!-- TAB 5: ABOUT -->
  {#if activeTab === 'about'}
    <div class="about-panel">
      <h2>yt-dlp GUI <span class="author">by AL</span></h2>
      <p>Interfaccia desktop leggera basata su Rust, Tauri v2 e Svelte 5.</p>
      <ul class="about-list">
        <li>Motore: <strong>yt-dlp + FFmpeg + FFprobe + Deno + AtomicParsley</strong></li>
        <li>Funzioni: Multilink, MP4 Compatibile (H.264/AAC), Sniffer invisibile, Cronologia</li>
        <li>Cartella binari: <code>%LOCALAPPDATA%\com.al.ytdlp-gui\bin</code></li>
      </ul>
    </div>
  {/if}
</main>
<style>
  :global(html),
  :global(body) {
    margin: 0;
    padding: 0;
    background-color: #161616;
    color: #e0e0e0;
    color-scheme: dark;
    font-family: 'Cascadia Code', 'JetBrains Mono', 'Fira Code', Consolas, 'Courier New', monospace;
    font-size: 13px;
  }

  .container {
    max-width: 760px;
    margin: 1.2rem auto;
    padding: 0 1rem;
  }

  .top-header {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 0.75rem;
    margin-bottom: 0.9rem;
    flex-wrap: wrap;
  }

  h1 {
    margin: 0;
    font-size: 1.15rem;
    font-weight: 700;
    color: #00ff66;
    letter-spacing: 0.03em;
    text-transform: uppercase;
  }

  h1::before {
    content: '> ';
    color: #0f62fe;
  }

  .author {
    font-size: 0.76rem;
    font-weight: 400;
    color: #8d8d8d;
    text-transform: none;
    margin-left: 0.35rem;
  }

  .status-pill {
    padding: 0.3rem 0.65rem;
    background-color: #202020;
    color: #f1c21b;
    border: 1px solid #393939;
    border-radius: 3px;
    font-size: 0.72rem;
  }

  .status-pill.ready {
    color: #00ff66;
    border-color: #1f4d32;
    background-color: #16241b;
  }

  /* Barra Tab */
  .tabs-nav {
    display: flex;
    gap: 0.25rem;
    border-bottom: 1px solid #393939;
    margin-bottom: 1rem;
  }

  .tab-btn {
    background: transparent;
    border: none;
    border-bottom: 2px solid transparent;
    color: #8d8d8d;
    padding: 0.55rem 0.9rem;
    font-family: inherit;
    font-size: 0.8rem;
    font-weight: 600;
    display: flex;
    align-items: center;
    gap: 0.45rem;
    border-radius: 0;
  }

  .tab-btn:hover {
    color: #e0e0e0;
    background-color: #202020;
  }

  .tab-btn.active {
    color: #00ff66;
    border-bottom-color: #00ff66;
  }

  .tab-badge {
    background-color: #0f62fe;
    color: #ffffff;
    font-size: 0.68rem;
    padding: 0.08rem 0.42rem;
    border-radius: 999px;
    font-weight: 700;
  }

  /* Sniffer */
  .sniffer-bar {
    display: flex;
    gap: 0.5rem;
    margin-bottom: 0.75rem;
  }

  input[type='text'] {
    flex: 1;
    padding: 0.5rem 0.65rem;
    background-color: #202020;
    color: #e0e0e0;
    border: 1px solid #393939;
    border-bottom: 1px solid #6f6f6f;
    border-radius: 3px;
    font-family: inherit;
    font-size: 0.78rem;
  }

  input[type='text']:focus {
    outline: 1px solid #00ff66;
  }

  .btn-sniffer {
    background-color: #7e22ce;
    color: #ffffff;
    border: none;
    font-weight: 700;
  }

  .btn-sniffer:hover {
    background-color: #9333ea;
  }

  .sniffed-panel {
    background-color: #1c1926;
    border: 1px solid #581c87;
    border-radius: 3px;
    padding: 0.6rem;
    margin-bottom: 0.8rem;
  }

  .sniffed-header {
    display: flex;
    justify-content: space-between;
    align-items: center;
    font-size: 0.74rem;
    color: #d8b4fe;
    margin-bottom: 0.4rem;
  }

  .btn-clear-small {
    padding: 0.2rem 0.5rem;
    font-size: 0.7rem;
    background: #2e1065;
    color: #e9d5ff;
    border: 1px solid #6b21a8;
  }

  .sniffed-list {
    display: flex;
    flex-direction: column;
    gap: 0.3rem;
    max-height: 110px;
    overflow-y: auto;
  }

  .sniffed-item {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    text-align: left;
    background: #14121b;
    border: 1px solid #3b0764;
    padding: 0.35rem 0.5rem;
    color: #f3e8ff;
    font-size: 0.72rem;
  }

  .sniffed-item:hover {
    border-color: #a855f7;
    background: #241b35;
  }

  .badge-type {
    background: #7e22ce;
    color: #fff;
    padding: 0.1rem 0.35rem;
    border-radius: 2px;
    font-weight: 700;
    flex-shrink: 0;
  }

  .stream-url {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  /* Download Form */
  .textarea-wrapper {
    margin-bottom: 0.7rem;
  }

  textarea {
    width: 100%;
    box-sizing: border-box;
    padding: 0.6rem;
    background-color: #202020;
    color: #00ff66;
    border: 1px solid #393939;
    border-bottom: 1px solid #6f6f6f;
    border-radius: 3px;
    font-family: inherit;
    font-size: 0.8rem;
    line-height: 1.4;
    resize: vertical;
  }

  textarea:focus {
    outline: 1px solid #00ff66;
    background-color: #262626;
  }

  .link-counter {
    text-align: right;
    font-size: 0.72rem;
    color: #8d8d8d;
    margin-top: 0.2rem;
  }

  .controls-row {
    display: flex;
    gap: 0.5rem;
    flex-wrap: wrap;
  }

  select,
  button {
    padding: 0.5rem 0.8rem;
    border-radius: 3px;
    font-family: inherit;
    font-size: 0.78rem;
    cursor: pointer;
  }

  select {
    background-color: #202020;
    color: #e0e0e0;
    border: 1px solid #393939;
    border-bottom: 1px solid #6f6f6f;
  }

  .action-buttons {
    display: flex;
    gap: 0.5rem;
    margin-left: auto;
  }

  .btn-start {
    background-color: #00cc52;
    color: #0a0a0a;
    border: none;
    font-weight: 700;
    text-transform: uppercase;
  }

  .btn-start:hover:not(:disabled) {
    background-color: #00ff66;
  }

  .btn-start:disabled {
    background-color: #2a2a2a;
    color: #666666;
    cursor: not-allowed;
  }

  .btn-stop {
    background-color: #da1e28;
    color: #ffffff;
    border: none;
    font-weight: 700;
    text-transform: uppercase;
  }

  .btn-folder {
    background-color: #202020;
    color: #e0e0e0;
    border: 1px solid #393939;
    border-bottom: 1px solid #6f6f6f;
  }

  .btn-folder:hover {
    border-color: #00ff66;
    color: #00ff66;
  }

  /* Progress & Terminal */
  .progress-box {
    margin-top: 1.1rem;
    background-color: #202020;
    padding: 0.85rem;
    border-radius: 3px;
    border: 1px solid #393939;
  }

  .bar-section {
    margin-bottom: 0.75rem;
  }

  .bar-header {
    display: flex;
    justify-content: space-between;
    font-size: 0.75rem;
    margin-bottom: 0.3rem;
    color: #c6c6c6;
  }

  .speed {
    color: #00ff66;
  }

  progress {
    width: 100%;
    height: 6px;
    accent-color: #00ff66;
  }

  .queue-progress {
    accent-color: #a855f7;
  }

  .log-terminal {
    margin-top: 0.7rem;
    background-color: #0a0a0a;
    color: #00e65c;
    border: 1px solid #333333;
    font-size: 0.72rem;
    line-height: 1.35;
    padding: 0.6rem;
    border-radius: 3px;
    height: 145px;
    overflow-y: auto;
    user-select: text;
  }

  .log-line {
    white-space: pre-wrap;
    word-break: break-word;
    margin-bottom: 2px;
  }

  /* History & Queue Cards */
  .section-header {
    display: flex;
    justify-content: space-between;
    align-items: center;
    font-size: 0.78rem;
    color: #8d8d8d;
    margin-bottom: 0.8rem;
  }

  .btn-link-action {
    background: transparent;
    border: none;
    color: #8d8d8d;
    padding: 0.2rem 0.4rem;
    font-size: 0.76rem;
  }

  .btn-link-action:hover {
    color: #fa4d56;
    text-decoration: underline;
  }

  .empty-state {
    background-color: #202020;
    border: 1px dashed #393939;
    padding: 2rem;
    text-align: center;
    color: #6f6f6f;
    border-radius: 4px;
  }

  .cards-list {
    display: flex;
    flex-direction: column;
    gap: 0.6rem;
    max-height: 400px;
    overflow-y: auto;
  }

  .history-card {
    display: flex;
    align-items: center;
    gap: 0.85rem;
    background-color: #202020;
    border: 1px solid #393939;
    border-radius: 6px;
    padding: 0.6rem;
  }

  .thumb {
    width: 96px;
    height: 54px;
    object-fit: cover;
    border-radius: 4px;
    flex-shrink: 0;
    background-color: #111;
  }

  .thumb-placeholder {
    width: 96px;
    height: 54px;
    border-radius: 4px;
    background-color: #141414;
    border: 1px solid #333;
    display: flex;
    align-items: center;
    justify-content: center;
    font-size: 0.68rem;
    color: #666;
    flex-shrink: 0;
  }

  .history-info {
    flex: 1;
    min-width: 0;
  }

  .history-title {
    font-weight: 700;
    color: #f4f4f4;
    font-size: 0.82rem;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    margin-bottom: 0.35rem;
  }

  .history-meta {
    display: flex;
    align-items: center;
    gap: 0.4rem;
    font-size: 0.72rem;
    color: #8d8d8d;
    flex-wrap: wrap;
  }

  .platform-badge {
    background-color: rgba(15, 98, 254, 0.2);
    color: #6ea6ff;
    border: 1px solid rgba(15, 98, 254, 0.4);
    padding: 0.08rem 0.45rem;
    border-radius: 3px;
    font-weight: 600;
  }

  .btn-requeue {
    background-color: #262626;
    color: #00ff66;
    border: 1px solid #393939;
    font-size: 0.72rem;
    padding: 0.35rem 0.6rem;
    flex-shrink: 0;
  }

  .btn-requeue:hover {
    border-color: #00ff66;
    background-color: #1b241e;
  }

  .queue-card {
    display: flex;
    align-items: center;
    gap: 0.6rem;
    background-color: #202020;
    border: 1px solid #393939;
    padding: 0.55rem 0.75rem;
    border-radius: 4px;
    font-size: 0.76rem;
  }

  .queue-card.active-item {
    border-color: #00ff66;
    background-color: #18221b;
  }

  .queue-num {
    color: #00ff66;
    font-weight: 700;
  }

  .queue-url {
    flex: 1;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .badge-live {
    background: #00cc52;
    color: #0a0a0a;
    padding: 0.1rem 0.4rem;
    border-radius: 3px;
    font-weight: 700;
  }

  /* Settings & About */
  .settings-panel,
  .about-panel {
    background-color: #202020;
    border: 1px solid #393939;
    border-radius: 4px;
    padding: 1.1rem;
    display: flex;
    flex-direction: column;
    gap: 1rem;
  }

  .setting-row {
    display: flex;
    flex-direction: column;
    gap: 0.35rem;
    font-size: 0.78rem;
    color: #c6c6c6;
  }

  .checkbox-setting {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    font-size: 0.78rem;
    color: #e0e0e0;
    cursor: pointer;
  }

  .about-panel h2 {
    margin: 0;
    font-size: 1rem;
    color: #00ff66;
  }

  .about-panel p {
    margin: 0;
    color: #c6c6c6;
    font-size: 0.8rem;
  }

  .about-list {
    margin: 0;
    padding-left: 1.2rem;
    color: #a8a8a8;
    font-size: 0.76rem;
    line-height: 1.7;
  }
  .dir-picker-group {
    display: flex;
    gap: 0.5rem;
    align-items: center;
  }

</style>
