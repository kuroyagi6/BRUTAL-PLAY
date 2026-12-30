//! The phone page. It began as the `PAGE` string from electron/remotePage.cjs;
//! that file is gone, so edit it here (update the length in tests.rs).
//! Kept in a .rs raw string rather than include_str!("page.html") because rustc
//! normalises CRLF in source files, so a core.autocrlf checkout still embeds LF,
//! exactly as the JS template literal did.

pub const PAGE: &str = r####"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8" />
<meta name="viewport" content="width=device-width, initial-scale=1, maximum-scale=1, user-scalable=no" />
<meta name="theme-color" content="#0a0a0a" />
<link rel="manifest" href="/manifest.webmanifest" />
<link rel="icon" type="image/png" sizes="192x192" href="/icon-192.png" />
<link rel="apple-touch-icon" href="/icon-192.png" />
<title>BRUTAL REMOTE</title>
<style>
  :root { --accent:#00FF41; --bg:#0a0a0a; --panel:#141414; --line:#2a2a2a; --fg:#f4f4f4; --dim:#8a8a8a; }
  * { box-sizing:border-box; -webkit-tap-highlight-color:transparent; }
  html,body { margin:0; height:100%; }
  body {
    background:var(--bg); color:var(--fg); overscroll-behavior:none;
    font-family:ui-monospace,SFMono-Regular,Menlo,Consolas,monospace;
    display:flex; flex-direction:column; min-height:100dvh;
  }
  header {
    padding:16px; border-bottom:3px solid var(--fg); display:flex;
    align-items:center; justify-content:space-between;
  }
  header .brand { font-weight:800; letter-spacing:2px; font-size:15px; }
  header .dot { width:10px; height:10px; background:var(--dim); border:1px solid var(--fg); }
  header .dot.live { background:var(--accent); }
  header .right { display:flex; align-items:center; gap:12px; }
  header .install {
    display:none; background:var(--accent); color:#000; border:2px solid var(--fg);
    font:inherit; font-weight:800; font-size:11px; letter-spacing:1px; padding:6px 10px;
  }
  header .install.show { display:inline-block; }
  .tabs { display:flex; border-bottom:3px solid var(--fg); }
  .tabs button {
    flex:1; padding:14px; background:transparent; color:var(--dim); border:0;
    font:inherit; font-weight:700; letter-spacing:1px; text-transform:uppercase; font-size:13px;
  }
  .tabs button.active { background:var(--accent); color:#000; }
  main { flex:1; overflow-y:auto; -webkit-overflow-scrolling:touch; }
  .view { display:none; padding:20px; }
  .view.active { display:block; }

  .art {
    position:relative; width:100%; aspect-ratio:1; background:var(--panel);
    border:3px solid var(--fg); display:flex; align-items:center; justify-content:center;
    margin-bottom:18px; font-size:64px; color:var(--line); overflow:hidden;
  }
  .art img { position:absolute; inset:0; width:100%; height:100%; object-fit:cover; display:none; }
  .art img.show { display:block; }
  .title { font-size:22px; font-weight:800; line-height:1.15; word-break:break-word; }
  .artist { color:var(--dim); margin-top:4px; font-size:14px; word-break:break-word; }
  .scrub { margin:18px 0 4px; }
  input[type=range]{ width:100%; accent-color:var(--accent); height:26px; }
  .times { display:flex; justify-content:space-between; color:var(--dim); font-size:12px; }

  .controls { display:flex; align-items:center; justify-content:center; gap:14px; margin:20px 0; }
  .btn {
    background:var(--panel); color:var(--fg); border:3px solid var(--fg); font:inherit;
    font-weight:800; padding:0; cursor:pointer; user-select:none;
    display:flex; align-items:center; justify-content:center;
  }
  .btn:active { transform:translate(2px,2px); }
  .btn.round { width:60px; height:60px; border-radius:50%; font-size:20px; }
  .btn.play { width:82px; height:82px; background:var(--accent); color:#000; font-size:26px; }
  .btn.sm { width:48px; height:48px; font-size:16px; }
  .btn.on { background:var(--accent); color:#000; }
  .controls.sub { gap:22px; margin:4px 0 10px; }
  .repeatDot { position:relative; }
  .repeatDot::after {
    content:'1'; position:absolute; top:-2px; right:-2px; width:16px; height:16px;
    background:#000; color:var(--accent); border:2px solid var(--accent); border-radius:50%;
    font-size:9px; font-weight:800; line-height:12px; text-align:center; display:none;
  }
  .repeatDot.one::after { display:block; }

  .vol { display:flex; align-items:center; gap:12px; margin-top:8px; }
  .vol span { font-size:12px; color:var(--dim); width:38px; text-align:right; }

  .hint { color:var(--dim); font-size:12px; line-height:1.5; margin:6px 0 16px; }
  .trustnote { display:none; border:3px solid #ffb454; background:#241a0c; color:#ffe2b8; padding:12px; font-size:12px; line-height:1.5; margin:0 0 16px; }
  .trustnote.show { display:block; }
  .trustnote b { color:#fff; }
  .vplayer { width:100%; background:#000; border:3px solid var(--fg); display:block; margin:0; aspect-ratio:16/9; }
  .vwrap { position:relative; margin-bottom:10px; }
  .vbar { display:none; align-items:center; gap:8px; padding:6px 8px; background:var(--panel); border:3px solid var(--fg); border-top:0; }
  .vwrap.stream .vbar { display:flex; }
  .vbar input { flex:1; min-width:0; }
  .vbar .vt { font-size:11px; color:var(--dim); min-width:44px; text-align:center; font-variant-numeric:tabular-nums; }
  .vbtn { width:40px; height:40px; flex-shrink:0; background:transparent; color:var(--fg); border:2px solid var(--fg); font:inherit; font-size:15px; font-weight:800; cursor:pointer; }
  .vwrap:fullscreen { background:#000; display:flex; flex-direction:column; justify-content:center; }
  .vwrap:fullscreen .vplayer { border:0; flex:1; min-height:0; height:100%; aspect-ratio:auto; }
  .vwrap:fullscreen .vbar { border:0; background:rgba(0,0,0,.65); }
  .vactions { display:none; gap:8px; margin:0 0 6px; }
  .vactions.show { display:flex; }
  .vactions button { flex:1; background:var(--panel); color:var(--fg); border:2px solid var(--fg); font:inherit; font-weight:800; font-size:11px; letter-spacing:.5px; padding:10px 6px; cursor:pointer; }
  .vactions button[hidden] { display:none; }
  .pcnow { display:none; align-items:center; gap:8px; border:3px solid var(--accent); padding:8px 10px; margin:0 0 12px; font-size:12px; }
  .pcnow.show { display:flex; }
  .pcnow span { flex:1; min-width:0; overflow:hidden; text-overflow:ellipsis; white-space:nowrap; }
  .pcnow b { color:var(--accent); }
  ul.lib li .vthumb { width:96px; height:54px; flex-shrink:0; background:var(--panel); border:1px solid var(--line); object-fit:cover; }
  ul.lib li .vprog { height:3px; background:var(--line); margin-top:6px; }
  ul.lib li .vprog i { display:block; height:100%; background:var(--accent); }
  ul.lib li .a .resume { color:var(--accent); }
  ul.lib li .a .tag { color:var(--accent); }
  ul.lib li .a .tag.warn { color:#ffb454; }
  ul.lib li.empty { color:var(--dim); font-size:12px; line-height:1.5; cursor:default; }
  .target { display:flex; gap:0; border:3px solid var(--fg); margin-bottom:14px; }
  .target button {
    flex:1; padding:12px; background:transparent; color:var(--dim); border:0; font:inherit;
    font-weight:800; letter-spacing:1px; text-transform:uppercase; font-size:13px; cursor:pointer;
  }
  .target button + button { border-left:3px solid var(--fg); }
  .target button.active { background:var(--accent); color:#000; }
  .target.small button { padding:9px 4px; font-size:11px; }
  ul.lib li .save {
    flex-shrink:0; width:40px; height:40px; background:transparent; border:2px solid var(--line);
    color:var(--fg); font:inherit; font-size:16px; font-weight:800; cursor:pointer;
  }
  ul.lib li .save.done { border-color:var(--accent); color:var(--accent); }
  ul.lib li .save.wait { color:var(--dim); }
  .savebar { display:flex; align-items:center; gap:8px; margin:0 0 12px; font-size:11px; color:var(--dim); text-transform:uppercase; letter-spacing:.5px; }
  .savebar span { flex:1; min-width:0; overflow:hidden; text-overflow:ellipsis; white-space:nowrap; }
  .savebar button { background:var(--panel); color:var(--fg); border:2px solid var(--fg); font:inherit; font-weight:800; font-size:11px; padding:8px 10px; cursor:pointer; flex-shrink:0; }
  .search { width:100%; padding:12px; background:var(--panel); border:3px solid var(--fg); color:var(--fg); font:inherit; font-size:15px; margin-bottom:12px; }
  ul.lib { list-style:none; margin:0; padding:0; }
  ul.lib li {
    padding:10px; border:2px solid var(--line); margin-bottom:8px; cursor:pointer;
    display:flex; align-items:center; gap:12px;
  }
  ul.lib li.playing { border-color:var(--accent); background:rgba(0,255,65,.08); }
  ul.lib li .thumb { width:42px; height:42px; flex-shrink:0; background:var(--panel); border:1px solid var(--line); object-fit:cover; }
  ul.lib li .meta { min-width:0; flex:1; }
  ul.lib li .n { font-weight:700; font-size:14px; white-space:nowrap; overflow:hidden; text-overflow:ellipsis; }
  ul.lib li .a { color:var(--dim); font-size:12px; white-space:nowrap; overflow:hidden; text-overflow:ellipsis; }
  .phoneNow {
    position:sticky; bottom:0; background:var(--panel); border-top:3px solid var(--fg);
    padding:10px 14px; display:none; align-items:center; gap:12px;
  }
  .phoneNow.show { display:flex; }
  .phoneNow .thumb { width:40px; height:40px; flex-shrink:0; background:var(--bg); border:1px solid var(--line); object-fit:cover; }
  .phoneNow .badge { font-size:10px; font-weight:800; color:#000; background:var(--accent); padding:2px 5px; flex-shrink:0; }
  .phoneNow .badge:empty { display:none; }
  .phoneNow .n { flex:1; min-width:0; font-size:13px; font-weight:700; white-space:nowrap; overflow:hidden; text-overflow:ellipsis; }

  /* PIN login overlay */
  .login {
    position:fixed; inset:0; background:var(--bg); z-index:50; display:flex;
    flex-direction:column; align-items:center; justify-content:center; padding:28px; gap:16px;
  }
  .login.hidden { display:none; }
  .login h1 { font-size:20px; letter-spacing:2px; margin:0; }
  .login p { color:var(--dim); font-size:12px; margin:0; text-align:center; }
  .login input {
    width:200px; text-align:center; font-size:34px; letter-spacing:12px; padding:14px;
    background:var(--panel); border:3px solid var(--fg); color:var(--fg); font-family:inherit;
  }
  .login button {
    width:200px; padding:16px; background:var(--accent); color:#000; border:3px solid var(--fg);
    font:inherit; font-weight:800; letter-spacing:1px; font-size:15px; cursor:pointer;
  }
  .login button.ghost { background:transparent; color:var(--fg); }
  .login .err { color:#ff5555; font-size:12px; min-height:16px; }
  .login.help { display:none; z-index:60; }
  .login.help.show { display:flex; }
  .help ol { margin:0; padding-left:22px; max-width:320px; font-size:14px; line-height:1.6; }
  .help li { margin:6px 0; }
  .help b { color:var(--accent); }

  /* transient toast */
  .toast {
    position:fixed; left:50%; bottom:80px; transform:translateX(-50%);
    background:#2a1414; border:3px solid #ff5555; color:#ffdede; padding:12px 16px;
    font-size:12px; font-weight:700; text-transform:uppercase; letter-spacing:.5px;
    max-width:88%; text-align:center; z-index:40; display:none;
  }
  .toast.show { display:block; }
</style>
</head>
<body>
  <!-- PIN gate -->
  <div id="login" class="login">
    <h1>BRUTAL // REMOTE</h1>
    <p>ENTER THE 4-DIGIT PIN SHOWN ON THE PC</p>
    <input id="pin" inputmode="numeric" pattern="[0-9]*" maxlength="4" placeholder="----" />
    <button onclick="doAuth()">UNLOCK</button>
    <button id="offBtn" class="ghost" style="display:none" onclick="goOffline()">PLAY SAVED SONGS</button>
    <div id="pinErr" class="err"></div>
  </div>

  <header>
    <span class="brand">BRUTAL // REMOTE</span>
    <span class="right">
      <button id="installBtn" class="install">INSTALL APP</button>
      <span id="live" class="dot" title="connection"></span>
    </span>
  </header>
  <div class="tabs">
    <button id="tabRemote" class="active" onclick="showView('remote')">REMOTE</button>
    <button id="tabPhone" onclick="showView('phone')">MUSIC</button>
    <button id="tabVideo" onclick="showView('video')">VIDEO</button>
  </div>
  <main>
    <!-- REMOTE: controls the PC -->
    <section id="viewRemote" class="view active">
      <div class="trustnote"></div>
      <div class="art"><img id="rArt" alt="" /><span id="rArtPh">♪</span></div>
      <div id="rTitle" class="title">NOTHING PLAYING</div>
      <div id="rArtist" class="artist"></div>
      <div class="scrub">
        <input id="rSeek" type="range" min="0" max="1000" value="0" />
        <div class="times"><span id="rCur">0:00</span><span id="rDur">0:00</span></div>
      </div>
      <div class="controls">
        <button class="btn round" onclick="cmd('prev')">⏮</button>
        <button id="rPlay" class="btn play" onclick="cmd('toggle')">▶</button>
        <button class="btn round" onclick="cmd('next')">⏭</button>
      </div>
      <div class="controls sub">
        <button id="rShuffle" class="btn round sm" title="shuffle" onclick="cmd('shuffle')">🔀</button>
        <button id="rRepeat" class="btn round sm repeatDot" title="repeat" onclick="cmd('repeat')">🔁</button>
      </div>
      <div class="vol">
        <button id="rMute" class="btn round" style="width:44px;height:44px;font-size:15px" onclick="cmd('mute')">🔊</button>
        <input id="rVol" type="range" min="0" max="100" value="100" />
        <span id="rVolLbl">100%</span>
      </div>
    </section>

    <!-- LIBRARY: play a track on the phone OR on the PC -->
    <section id="viewPhone" class="view">
      <div class="target">
        <button id="tgtPhone" class="active" onclick="setTarget('phone')">THIS PHONE</button>
        <button id="tgtPc" onclick="setTarget('pc')">PC</button>
      </div>
      <p id="libHint" class="hint">Tap a song to play it through THIS phone's speaker. Streamed from the PC over your hotspot — the PC keeps doing its own thing.</p>
      <div class="trustnote pcOnly"></div>
      <div class="target small">
        <button id="qAuto" onclick="setQuality('auto')">AUTO</button>
        <button id="qOrig" onclick="setQuality('original')">ORIGINAL</button>
        <button id="qSaver" onclick="setQuality('saver')">DATA SAVER</button>
      </div>
      <p id="qHint" class="hint"></p>
      <div id="listMode" class="target small">
        <button id="lmAll" class="active" onclick="setListMode(false)">ALL SONGS</button>
        <button id="lmSaved" onclick="setListMode(true)">SAVED (0)</button>
      </div>
      <div id="saveBar" class="savebar" style="display:none">
        <span id="saveTxt"></span>
        <button id="saveAllBtn" onclick="saveShown()">SAVE ALL SHOWN</button>
        <button id="saveStopBtn" onclick="stopSaving()" style="display:none">STOP</button>
      </div>
      <p id="saveHint" class="hint" style="display:none">To save songs on this phone for no signal, open BRUTAL from its https:// address (shown in Settings on the PC).</p>
      <input id="q" class="search" placeholder="SEARCH LIBRARY…" oninput="renderLib()" />
      <ul id="lib" class="lib"></ul>
    </section>

    <!-- VIDEO: stream a video from the PC and watch it on the phone -->
    <section id="viewVideo" class="view">
      <div class="target">
        <button id="vtPhone" class="active" onclick="setVTarget('phone')">THIS PHONE</button>
        <button id="vtPc" onclick="setVTarget('pc')">PC SCREEN</button>
      </div>
      <div class="trustnote vpcOnly"></div>
      <div id="vwrap" class="vwrap">
        <video id="vid" class="vplayer" controls playsinline webkit-playsinline preload="none"></video>
        <div class="vbar">
          <button id="vbPlay" class="vbtn" onclick="vToggle()">▶</button>
          <span id="vbCur" class="vt">0:00</span>
          <input id="vbSeek" type="range" min="0" max="1000" value="0" />
          <span id="vbDur" class="vt">--:--</span>
          <button class="vbtn" onclick="vFull()">⛶</button>
        </div>
      </div>
      <div id="vActions" class="vactions">
        <button id="vRestart" onclick="vStartOver()" hidden>⟲ START OVER</button>
        <button id="vToPcBtn" onclick="vToPc()">PLAY ON PC SCREEN</button>
      </div>
      <p id="vHint" class="hint">Tap a video to stream it from the PC and watch it here. It picks up where you left off.</p>
      <div id="vPcNow" class="pcnow">
        <span>ON THE PC: <b id="vPcName"></b></span>
        <button class="vbtn" onclick="cmd('videoToggle')">⏯</button>
        <button class="vbtn" onclick="vPcStop()">■</button>
      </div>
      <div id="vQual" style="display:none">
        <div class="target small">
          <button id="vqAuto" onclick="setQuality('auto')">AUTO</button>
          <button id="vqOrig" onclick="setQuality('original')">ORIGINAL</button>
          <button id="vqSaver" onclick="setQuality('saver')">DATA SAVER</button>
        </div>
        <p id="vqHint" class="hint"></p>
      </div>
      <input id="vq" class="search" placeholder="SEARCH VIDEOS…" oninput="renderVids()" />
      <ul id="vlib" class="lib"></ul>
    </section>
  </main>

  <div id="phoneNow" class="phoneNow">
    <img id="pArt" class="thumb" alt="" />
    <span id="pName" class="n"></span>
    <span id="pBadge" class="badge"></span>
    <button id="pPrev" class="btn round" style="width:40px;height:40px;font-size:14px" onclick="phonePrev()">⏮</button>
    <button id="pPlay" class="btn round" style="width:40px;height:40px;font-size:14px" onclick="phoneToggle()">⏸</button>
    <button id="pNext" class="btn round" style="width:40px;height:40px;font-size:14px" onclick="phoneNext()">⏭</button>
  </div>

  <div id="toast" class="toast"></div>
  <div id="installHelp" class="login help">
    <h1>INSTALL BRUTAL</h1>
    <ol id="installSteps"></ol>
    <button id="installOk">GOT IT</button>
  </div>

  <audio id="phoneAudio"></audio>

<script>
(function(){
  var fmt = function(s){ s=Math.max(0,Math.floor(s||0)); var m=Math.floor(s/60); var r=s%60; return m+':'+(r<10?'0':'')+r; };
  var seeking = false;
  var started = false;
  var toastTimer;
  function toast(msg){
    var el = document.getElementById('toast');
    el.textContent = msg; el.classList.add('show');
    clearTimeout(toastTimer); toastTimer = setTimeout(function(){ el.classList.remove('show'); }, 3500);
  }
  function relock(){
    // Lost access (kicked / server restarted). Back to the PIN screen.
    started = false;
    if(es){ try{ es.close(); }catch(_){} }
    document.getElementById('live').classList.remove('live');
    document.getElementById('login').classList.remove('hidden');
    document.getElementById('pinErr').textContent = 'DISCONNECTED — ENTER PIN AGAIN';
  }

  // ---- AUTH ----
  function params(){ var o={}; location.search.replace(/^\?/,'').split('&').forEach(function(kv){ if(!kv) return; var p=kv.split('='); o[decodeURIComponent(p[0])]=decodeURIComponent(p[1]||''); }); return o; }
  window.doAuth = function(){
    var pin = document.getElementById('pin').value.trim();
    document.getElementById('pinErr').textContent = '';
    fetch('/auth',{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify({pin:pin})})
      .then(function(r){ if(r.ok){ unlock(); } else { document.getElementById('pinErr').textContent='WRONG PIN'; } })
      .catch(function(){ document.getElementById('pinErr').textContent='NO CONNECTION'; });
  };
  function unlock(){
    document.getElementById('login').classList.add('hidden');
    if(!started){ started = true; connect(); wakeTrust(); }
  }

  // ---------- TRUST: only phones allowed on the PC can control it ----------
  // The page asks /me whether it may, shows the steps if not, and re-asks for a
  // few minutes so the notice goes away by itself once the PC allows it.
  var ME = { name:'', trusted:null }, trustTimer = null, trustUntil = 0;
  function renderTrust(){
    document.querySelectorAll('.trustnote').forEach(function(el){
      el.innerHTML = "THIS PHONE CAN'T CONTROL THE PC YET.<br>On the PC: <b>Settings → PHONE REMOTE → DEVICES</b>, then tap <b>TRUST</b> next to <b class=\"tnName\"></b>.";
      el.querySelector('.tnName').textContent = ME.name || 'this phone';
      var cl = el.classList;
      var where = cl.contains('pcOnly') ? target === 'pc' : cl.contains('vpcOnly') ? vtarget === 'pc' : true;
      cl.toggle('show', ME.trusted === false && where);
    });
  }
  function wakeTrust(){ trustUntil = Date.now() + 5*60*1000; checkTrust(); }
  function checkTrust(){
    clearTimeout(trustTimer);
    fetch('/me', { cache:'no-store' }).then(function(r){ return r.ok ? r.json() : null; }).then(function(m){
      if(!m) return;
      var was = ME.trusted;
      ME = m; renderTrust();
      if(m.trusted && was === false) toast('THIS PHONE CAN NOW CONTROL THE PC');
      if(!m.trusted && Date.now() < trustUntil) trustTimer = setTimeout(checkTrust, 4000);
    }).catch(function(){});
  }
  function boot(){
    // Already authed? (cookie present). Otherwise show the PIN screen, auto-
    // submitting a ?pin= from a scanned QR.
    fetch('/library').then(function(r){
      if(r.ok){ unlock(); }
      else {
        if(CAN_SAVE && savedCount()>0) document.getElementById('offBtn').style.display = '';
        var p = params();
        if(p.pin){ document.getElementById('pin').value = p.pin; window.doAuth(); }
      }
    }).catch(function(){
      // Can't reach the PC at all (no signal, Tailscale off, PC asleep).
      if(CAN_SAVE && savedCount()>0) window.goOffline();
      else document.getElementById('pinErr').textContent = "CAN'T REACH THE PC — IS TAILSCALE ON?";
    });
  }

  // ---- REMOTE: receive PC state over SSE ----
  var es;
  function connect(){
    es = new EventSource('/events');
    es.onopen = function(){ document.getElementById('live').classList.add('live'); };
    es.onerror = function(){
      document.getElementById('live').classList.remove('live');
      // Distinguish a transient drop from a revoked token: a quick auth probe.
      fetch('/library').then(function(r){ if(r.status===401) relock(); }).catch(function(){});
    };
    es.onmessage = function(e){ try { applyState(JSON.parse(e.data)); } catch(_){} };
    // The PC's library changed (import, remove): refresh the lists in place.
    es.addEventListener('library', function(){ loadLib(); });
    es.addEventListener('videos', function(){ loadVids(); });
  }
  var shownArtId = null;
  function applyState(s){
    document.getElementById('rTitle').textContent = s.name || 'NOTHING PLAYING';
    document.getElementById('rArtist').textContent = s.artist || '';
    document.getElementById('rPlay').textContent = s.isPlaying ? '⏸' : '▶';
    document.getElementById('rDur').textContent = fmt(s.duration);
    document.getElementById('rCur').textContent = fmt(s.progress);
    if(!seeking){
      var seek = document.getElementById('rSeek');
      seek.value = s.duration>0 ? Math.round(1000*s.progress/s.duration) : 0;
    }
    var vol = Math.round((s.isMuted?0:s.volume)*100);
    document.getElementById('rVol').value = vol;
    document.getElementById('rVolLbl').textContent = vol+'%';
    var mute = document.getElementById('rMute');
    mute.textContent = s.isMuted ? '🔇' : '🔊';
    mute.classList.toggle('on', !!s.isMuted);
    // Shuffle + repeat reflect the PC's live modes.
    document.getElementById('rShuffle').classList.toggle('on', !!s.isShuffle);
    var rep = document.getElementById('rRepeat');
    var mode = s.repeatMode || 'none';
    rep.classList.toggle('on', mode!=='none');
    rep.classList.toggle('one', mode==='one');
    window.__dur = s.duration||0;
    // Cover art — only swap when the track changes.
    if(s.trackId !== shownArtId){
      shownArtId = s.trackId;
      var img = document.getElementById('rArt'), ph = document.getElementById('rArtPh');
      if(s.trackId){
        img.onload = function(){ img.classList.add('show'); ph.style.display='none'; };
        img.onerror = function(){ img.classList.remove('show'); ph.style.display=''; };
        img.src = '/art/'+encodeURIComponent(s.trackId);
      } else { img.classList.remove('show'); img.removeAttribute('src'); ph.style.display=''; }
    }
  }
  window.cmd = function(type,value,at){
    var b = { type:type, value:value };
    if(at != null) b.at = at;
    return fetch('/command',{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify(b)})
      .then(function(r){
        if(r.status===403){ toast('NOT ALLOWED YET — SEE THE STEPS ON SCREEN'); ME.trusted = false; wakeTrust(); }
        else if(r.status===401){ relock(); }
        return r.ok;
      }).catch(function(){ return false; });
  };
  var seek = document.getElementById('rSeek');
  seek.addEventListener('input', function(){ seeking = true; });
  seek.addEventListener('change', function(){
    var t = (window.__dur||0) * (seek.value/1000);
    window.cmd('seek', t);
    setTimeout(function(){ seeking = false; }, 400);
  });
  var rVol = document.getElementById('rVol');
  rVol.addEventListener('change', function(){ window.cmd('volume', rVol.value/100); });

  // ---- LIBRARY: browse + play on phone OR on the PC ----
  var LIB = [];
  var lastRendered = [];            // the list order currently shown (drives phone auto-advance)
  var current = null;               // track playing on THIS phone
  var target = 'phone';             // where a tapped song plays: 'phone' | 'pc'
  var showSaved = false;            // MUSIC list: every song, or only those saved on this phone
  var audio = document.getElementById('phoneAudio');
  function loadLib(){
    fetch('/library').then(function(r){ if(!r.ok) throw new Error('library '+r.status); return r.json(); })
      .then(function(d){ LIB = d||[]; renderLib(); })
      .catch(function(){ renderLib(); });
  }
  window.setTarget = function(v){
    target = v;
    renderTrust();
    if(v === 'pc' && ME.trusted === false) wakeTrust();
    document.getElementById('tgtPhone').classList.toggle('active', v==='phone');
    document.getElementById('tgtPc').classList.toggle('active', v==='pc');
    document.getElementById('libHint').textContent = v==='pc'
      ? "Tap a song and the PC plays it (through the PC's speakers). Great for a second room — pick a different song here than what's playing on the phone."
      : "Tap a song to play it through THIS phone's speaker. Streamed from the PC — the PC keeps doing its own thing.";
  };
  window.setListMode = function(saved){
    showSaved = !!saved;
    document.getElementById('lmAll').classList.toggle('active', !showSaved);
    document.getElementById('lmSaved').classList.toggle('active', showSaved);
    renderLib();
  };
  function playFromList(t){
    if(target==='pc'){
      window.cmd('playTrack', t.id);   // tell the PC to play it
      showView('remote');              // jump to REMOTE so you see it start
    } else {
      playOnPhone(t);
    }
  }
  function listSource(){
    if(!showSaved) return LIB;
    return Object.keys(SAVED).map(function(k){ return SAVED[k]; })
      .sort(function(a,b){ return (a.ts||0)-(b.ts||0); });
  }
  window.renderLib = function(){
    var q = (document.getElementById('q').value||'').toLowerCase();
    var ul = document.getElementById('lib');
    var items = listSource().filter(function(t){
      return !q || ((t.name||'')+' '+(t.artist||'')+' '+(t.album||'')).toLowerCase().indexOf(q)>=0;
    }).slice(0, showSaved ? 3000 : 300);
    lastRendered = items;
    ul.innerHTML = '';
    items.forEach(function(t){
      var li = document.createElement('li');
      if(current && current.id===t.id) li.className='playing';
      var img = document.createElement('img'); img.className='thumb'; img.loading='lazy';
      if(SAVED[t.id] && CAN_SAVE){ setImg(img, t); }
      else {
        img.src = '/art/'+encodeURIComponent(t.id);
        img.onerror = function(){ img.style.visibility='hidden'; };
      }
      var meta = document.createElement('div'); meta.className='meta';
      var n = document.createElement('div'); n.className='n'; n.textContent = t.name || 'UNKNOWN';
      var a = document.createElement('div'); a.className='a'; a.textContent = (t.artist||'')+(t.album?' — '+t.album:'');
      meta.appendChild(n); meta.appendChild(a);
      li.appendChild(img); li.appendChild(meta);
      if(CAN_SAVE){
        var b = document.createElement('button'); b.className='save';
        if(SAVED[t.id]){ b.textContent='✓'; b.classList.add('done'); b.title='Saved on this phone (tap to remove)'; }
        else if(queued(t.id)){ b.textContent='…'; b.classList.add('wait'); b.title='Saving'; }
        else { b.textContent='⬇'; b.title='Save on this phone for no signal'; }
        b.onclick = function(e){
          e.stopPropagation();
          if(SAVED[t.id]){ if(confirm('Remove "'+(t.name||'this song')+'" from this phone?')) unsaveTrack(t.id); }
          else if(!queued(t.id)){ queueSave([t]); }
        };
        li.appendChild(b);
      }
      li.onclick = function(){ playFromList(t); };
      ul.appendChild(li);
    });
    updateSaveBar();
  };

  // ---- QUALITY: original file, or 128 kbps MP3 when the signal is weak ----
  // AUTO starts at full quality and switches to the data saver for the rest
  // of the visit once playback stalls, a preload crawls, or the phone reports
  // a slow / data-saving connection. The PC converts and caches the MP3.
  var MODE = (function(){ try{ return localStorage.getItem('bq') || 'auto'; }catch(_){ return 'auto'; } })();
  var autoSaver = false;
  function slowNet(){
    var c = navigator.connection; if(!c) return false;
    if(c.saveData) return true;
    var t = c.effectiveType || '';
    return t==='slow-2g' || t==='2g' || t==='3g';
  }
  function saverNow(){ return MODE==='saver' || (MODE==='auto' && (autoSaver || slowNet())); }
  function streamUrl(id, saver){ return '/stream/'+encodeURIComponent(id)+(saver ? '?q=saver' : ''); }
  window.setQuality = function(m){
    MODE = m; try{ localStorage.setItem('bq', m); }catch(_){}
    if(m!=='auto') autoSaver = false;
    renderQuality();
    if(pre && pre.saver!==saverNow()) cancelPre();
    videoQualityChanged();
  };
  function renderQuality(){
    document.getElementById('qAuto').classList.toggle('active', MODE==='auto');
    document.getElementById('qOrig').classList.toggle('active', MODE==='original');
    document.getElementById('qSaver').classList.toggle('active', MODE==='saver');
    var h = MODE==='original' ? 'ORIGINAL: the file exactly as it is on the PC. Best sound, most data.'
      : MODE==='saver' ? 'DATA SAVER: 128 kbps MP3, about 1 MB a minute. Saved songs use it too.'
      : 'AUTO: full quality, switching to 128 kbps MP3 when the signal struggles.' + (saverNow() ? ' DATA SAVER IS ON NOW.' : '');
    document.getElementById('qHint').textContent = h;
    document.getElementById('vqAuto').classList.toggle('active', MODE==='auto');
    document.getElementById('vqOrig').classList.toggle('active', MODE==='original');
    document.getElementById('vqSaver').classList.toggle('active', MODE==='saver');
    document.getElementById('vqHint').textContent = MODE==='original'
      ? 'ORIGINAL: the video as it is on the PC. Videos a phone can\'t play (MKV, AVI…) are repackaged or converted so they do.'
      : MODE==='saver' ? 'DATA SAVER: 480p, under 0.5 GB an hour. The PC shrinks it as you watch.'
      : 'AUTO: full quality, dropping to 480p when the video keeps stalling.' + (saverNow() ? ' DATA SAVER IS ON NOW.' : '');
  }
  function weakSignal(){
    if(MODE!=='auto' || autoSaver) return;
    autoSaver = true;
    renderQuality();
    toast('WEAK SIGNAL — SWITCHED TO DATA SAVER');
    if(pre && !pre.saver) cancelPre();   // refetch the next song smaller
    videoQualityChanged();
  }

  // ---- PLAYBACK on this phone ----
  var playToken = 0;
  var fromNetwork = false;   // current source streams from the PC (vs memory / saved)
  function playOnPhone(t){
    // Don't leave a video playing under the music.
    try { if(vid && !vid.paused) vid.pause(); } catch(_){}
    current = t;
    var my = ++playToken;
    showNow(t);
    if(SAVED[t.id] && CAN_SAVE){
      cachedUrl('/saved/'+t.id).then(function(url){
        if(my!==playToken){ if(url) URL.revokeObjectURL(url); return; }
        if(url) startSrc(url, true, 'SAVED'); else streamTrack(t);
      });
    } else {
      streamTrack(t);
    }
    renderLib();
  }
  function streamTrack(t){
    // The preloaded copy if it finished; otherwise stream (and drop a
    // half-done preload so it stops eating bandwidth).
    if(pre && pre.id===t.id && pre.url){
      var p = pre; pre = null;
      startSrc(p.url, true, p.real ? 'SAVER' : '');
      return;
    }
    cancelPre();
    var saver = saverNow();
    startSrc(streamUrl(t.id, saver), false, saver ? 'SAVER' : '');
  }
  function startSrc(src, isBlob, badge){
    var old = playingBlob;
    playingBlob = isBlob ? src : null;
    fromNetwork = !isBlob;
    audio.src = src;
    if(old && old!==src){ try{ URL.revokeObjectURL(old); }catch(_){} }
    audio.play().catch(function(){});
    document.getElementById('pBadge').textContent = badge || '';
  }
  function showNow(t){
    document.getElementById('pName').textContent = t.name || 'UNKNOWN';
    document.getElementById('pPlay').textContent = '⏸';
    setImg(document.getElementById('pArt'), t);
    document.getElementById('phoneNow').classList.add('show');
    setSession(t);
  }
  window.phoneToggle = function(){
    if(!current) return;
    if(audio.paused) audio.play().catch(function(){}); else audio.pause();
  };
  // Neighbours in the list as it's currently shown (search-filtered).
  function neighbour(step){
    if(!current) return null;
    for(var i=0;i<lastRendered.length;i++){
      if(lastRendered[i].id===current.id) return lastRendered[i+step]||null;
    }
    return null;
  }
  function nextInList(){ return neighbour(1); }
  window.phoneNext = function(){ var n=nextInList(); if(n) playOnPhone(n); };
  window.phonePrev = function(){
    var p = neighbour(-1);
    if(audio.currentTime > 3 || !p){ audio.currentTime = 0; return; }
    playOnPhone(p);
  };
  audio.addEventListener('play', function(){ document.getElementById('pPlay').textContent='⏸'; if(ms) ms.playbackState='playing'; });
  audio.addEventListener('pause', function(){ document.getElementById('pPlay').textContent='▶'; if(ms) ms.playbackState='paused'; });
  // A stall after playback got going = the connection can't keep up.
  audio.addEventListener('waiting', function(){ if(fromNetwork && audio.currentTime > 1) weakSignal(); });

  // ---- COVER ART (from the PC, or from this phone for saved songs) ----
  var artUrls = {};          // id -> blob: URL of saved art, kept for the visit
  function artFor(t){
    if(SAVED[t.id] && CAN_SAVE){
      if(artUrls[t.id]) return Promise.resolve(artUrls[t.id]);
      return cachedUrl('/saved-art/'+t.id).then(function(u){
        if(u){ artUrls[t.id] = u; return u; }
        return '/art/'+encodeURIComponent(t.id);
      });
    }
    return Promise.resolve('/art/'+encodeURIComponent(t.id));
  }
  function setImg(img, t){
    img.style.visibility = '';
    img.onerror = function(){ img.style.visibility='hidden'; };
    artFor(t).then(function(u){ if(u) img.src = u; else img.style.visibility='hidden'; });
  }

  // ---- LOCK SCREEN + EARBUDS (Media Session) ----
  // Title + cover on the lock screen / notification, and play, pause, next,
  // previous and seeking from there or from earbud / headset buttons.
  var ms = ('mediaSession' in navigator) ? navigator.mediaSession : null;
  function setSession(t){
    if(!ms || !window.MediaMetadata) return;
    var meta = { title: t.name || 'UNKNOWN', artist: t.artist || '', album: t.album || '' };
    try{ ms.metadata = new MediaMetadata(meta); }catch(_){}
    artFor(t).then(function(u){
      if(!u || current!==t) return;
      meta.artwork = [{ src: u.indexOf('blob:')===0 ? u : location.origin + u, sizes: '512x512' }];
      try{ ms.metadata = new MediaMetadata(meta); }catch(_){}
    });
  }
  function onAction(name, fn){ if(!ms) return; try{ ms.setActionHandler(name, fn); }catch(_){} }
  onAction('play', function(){ if(current) audio.play().catch(function(){}); });
  onAction('pause', function(){ audio.pause(); });
  onAction('nexttrack', function(){ window.phoneNext(); });
  onAction('previoustrack', function(){ window.phonePrev(); });
  onAction('seekto', function(d){ if(d && isFinite(d.seekTime)) audio.currentTime = d.seekTime; });
  onAction('seekbackward', function(d){ audio.currentTime = Math.max(0, audio.currentTime - ((d && d.seekOffset) || 10)); });
  onAction('seekforward', function(d){
    var to = audio.currentTime + ((d && d.seekOffset) || 10);
    audio.currentTime = isFinite(audio.duration) ? Math.min(audio.duration, to) : to;
  });
  var lastPos = 0;
  function syncPosition(){
    if(!ms || !ms.setPositionState) return;
    var d = audio.duration;
    if(!isFinite(d) || d<=0) return;     // a song still being converted has no length yet
    try{ ms.setPositionState({ duration: d, position: Math.min(audio.currentTime, d), playbackRate: audio.playbackRate || 1 }); }catch(_){}
  }
  audio.addEventListener('loadedmetadata', syncPosition);
  audio.addEventListener('durationchange', syncPosition);
  audio.addEventListener('seeked', syncPosition);
  audio.addEventListener('timeupdate', function(){ var now = Date.now(); if(now-lastPos > 5000){ lastPos = now; syncPosition(); } keepPcAwake(now); });

  // ---------- KEEP THE PC AWAKE: a ping every 2 min while a song or video plays, so the PC doesn't sleep mid-way ----------
  var lastAlive = 0;
  function keepPcAwake(now, media){
    if((media || audio).paused || now-lastAlive < 120000) return;
    lastAlive = now;
    fetch('/alive', { cache:'no-store' }).catch(function(){});
  }

  // ---- PRELOAD: download the next song while this one plays ----
  // Over mobile data each song otherwise starts from zero. Once the current
  // song has played a few seconds (so it got the bandwidth first), the next
  // one in the list is fetched whole into memory; playOnPhone then plays it
  // from there instantly. Only one preload at a time; skipped ones are freed.
  // Saved songs are skipped: they already play from the phone.
  var pre = null;          // { id, url, ctrl, saver (asked), real (got MP3) }
  var playingBlob = null;  // blob: URL the audio element is playing now
  var preTimer = null;
  function cancelPre(){
    if(!pre) return;
    if(pre.ctrl){ try{ pre.ctrl.abort(); }catch(_){} }
    if(pre.url){ try{ URL.revokeObjectURL(pre.url); }catch(_){} }
    pre = null;
  }
  function startPre(){
    var n = nextInList();
    if(!n || !window.fetch || !window.AbortController || !window.URL) return;
    if(SAVED[n.id] && CAN_SAVE) return;
    var saver = saverNow();
    if(pre && pre.id===n.id && pre.saver===saver) return;   // already preloading / preloaded
    cancelPre();
    var ctrl = new AbortController();
    var t0 = Date.now();
    var p = pre = { id:n.id, url:null, ctrl:ctrl, saver:saver, real:false };
    fetch(streamUrl(n.id, saver), { signal: ctrl.signal })
      .then(function(r){
        if(!r.ok) throw new Error('preload '+r.status);
        p.real = r.headers.get('X-Brutal-Saver')==='1';
        return r.blob();
      })
      .then(function(b){
        if(pre!==p) return;            // superseded while downloading
        // Took over a third of the song's length to fetch: too slow for full quality.
        if(!saver && n.duration > 0 && (Date.now()-t0)/1000 > n.duration/3) weakSignal();
        p.url = URL.createObjectURL(b); p.ctrl = null;
      })
      .catch(function(){ if(pre===p) pre = null; });
  }
  // Fires on start and on every resume; startPre is a no-op when already done.
  audio.addEventListener('playing', function(){
    clearTimeout(preTimer);
    preTimer = setTimeout(startPre, playingBlob ? 500 : 6000);
  });
  // Auto-advance so the phone plays through the list instead of stopping dead.
  audio.addEventListener('ended', function(){
    var n = nextInList();
    if(n){ playOnPhone(n); return; }
    document.getElementById('pPlay').textContent='▶';
  });

  // ---- SAVED SONGS: kept on this phone, play with no signal ----
  // Needs a secure page (the https:// Tailscale address): browsers only allow
  // offline storage there. Audio + cover go in Cache Storage; the song list
  // (names, artists) in localStorage, so it shows with no connection at all.
  var SAVE_CACHE = 'brutal-saved-v1';
  var CAN_SAVE = !!(window.isSecureContext && window.caches);
  var SAVED = (function(){ try{ return JSON.parse(localStorage.getItem('bsaved') || '{}') || {}; }catch(_){ return {}; } })();
  function storeSaved(){ try{ localStorage.setItem('bsaved', JSON.stringify(SAVED)); }catch(_){} }
  function savedCount(){ return Object.keys(SAVED).length; }
  function cachedUrl(key){
    return caches.open(SAVE_CACHE).then(function(c){ return c.match(key); })
      .then(function(r){ return r ? r.blob() : null; })
      .then(function(b){ return b ? URL.createObjectURL(b) : null; })
      .catch(function(){ return null; });
  }
  var saveQ = [];            // tracks waiting to be saved
  var saving = null;         // { t, ctrl } being saved now
  var saveDone = 0, saveTotal = 0;
  function queued(id){
    if(saving && saving.t.id===id) return true;
    for(var i=0;i<saveQ.length;i++) if(saveQ[i].id===id) return true;
    return false;
  }
  function queueSave(list){
    list.forEach(function(t){ if(!SAVED[t.id] && !queued(t.id)){ saveQ.push(t); saveTotal++; } });
    // Ask the browser not to clear saved songs when space runs low.
    if(navigator.storage && navigator.storage.persist) navigator.storage.persist().catch(function(){});
    pumpSave();
    renderLib();
  }
  function pumpSave(){
    if(saving) return;
    if(!saveQ.length){ saveDone = 0; saveTotal = 0; updateSaveBar(); return; }
    var t = saveQ.shift();
    var ctrl = new AbortController();
    saving = { t:t, ctrl:ctrl };
    updateSaveBar();
    var real = false;
    // Saved songs use the data saver (much smaller) unless ORIGINAL is chosen.
    fetch(streamUrl(t.id, MODE!=='original'), { signal: ctrl.signal })
      .then(function(r){
        if(!r.ok) throw new Error('save '+r.status);
        real = r.headers.get('X-Brutal-Saver')==='1';
        return r.blob();
      })
      .then(function(b){
        return caches.open(SAVE_CACHE).then(function(c){
          return c.put('/saved/'+t.id, new Response(b, { headers: { 'Content-Type': b.type || 'audio/mpeg' } }))
            .then(function(){
              return fetch('/art/'+encodeURIComponent(t.id), { signal: ctrl.signal })
                .then(function(ar){ if(ar.ok) return c.put('/saved-art/'+t.id, ar); })
                .catch(function(){});
            })
            .then(function(){
              SAVED[t.id] = { id:t.id, name:t.name, artist:t.artist, album:t.album, duration:t.duration, bytes:b.size, saver:real, ts:Date.now() };
              storeSaved();
            });
        });
      })
      .catch(function(e){
        if(e && e.name==='AbortError') return;
        if(e && e.name==='QuotaExceededError'){ saveQ = []; toast('PHONE STORAGE FULL — SAVING STOPPED'); return; }
        toast('COULD NOT SAVE '+String(t.name || 'A SONG').toUpperCase());
      })
      .then(function(){ saving = null; saveDone++; pumpSave(); renderLib(); });
  }
  window.saveShown = function(){
    var list = lastRendered.filter(function(t){ return !SAVED[t.id] && !queued(t.id); });
    if(!list.length){ toast('EVERYTHING SHOWN IS ALREADY SAVED'); return; }
    var secs = 0; list.forEach(function(t){ secs += t.duration || 240; });
    var est = MODE!=='original' ? ' (about '+mb(secs*16000)+')' : '';
    if(!confirm('Save '+list.length+' song'+(list.length===1?'':'s')+' on this phone'+est+'? Search first to save just an album or artist.')) return;
    queueSave(list);
  };
  window.stopSaving = function(){
    saveQ = [];
    if(saving){ try{ saving.ctrl.abort(); }catch(_){} }
  };
  function unsaveTrack(id){
    caches.open(SAVE_CACHE).then(function(c){ return Promise.all([c.delete('/saved/'+id), c.delete('/saved-art/'+id)]); })
      .catch(function(){})
      .then(function(){
        delete SAVED[id]; storeSaved();
        if(artUrls[id]){ try{ URL.revokeObjectURL(artUrls[id]); }catch(_){} delete artUrls[id]; }
        renderLib();
      });
  }
  function mb(b){ if(!b) return '0 MB'; return b >= 1e9 ? (b/1e9).toFixed(1)+' GB' : Math.max(1, Math.round(b/1e6))+' MB'; }
  function updateSaveBar(){
    var bar = document.getElementById('saveBar');
    if(!CAN_SAVE){ bar.style.display='none'; return; }
    bar.style.display = '';
    var ids = Object.keys(SAVED), bytes = 0;
    ids.forEach(function(k){ bytes += SAVED[k].bytes || 0; });
    var txt = saving ? 'SAVING '+(saveDone+1)+'/'+saveTotal+' — '+(saving.t.name || '') : ids.length+' SAVED · '+mb(bytes);
    document.getElementById('saveTxt').textContent = txt;
    document.getElementById('saveStopBtn').style.display = saving ? '' : 'none';
    document.getElementById('saveAllBtn').style.display = (saving || showSaved) ? 'none' : '';
    document.getElementById('lmSaved').textContent = 'SAVED ('+ids.length+')';
    if(!saving && navigator.storage && navigator.storage.estimate){
      navigator.storage.estimate().then(function(e){
        var left = (e.quota || 0) - (e.usage || 0);
        if(!saving && left > 0) document.getElementById('saveTxt').textContent = txt+' · '+mb(left)+' FREE';
      }).catch(function(){});
    }
  }
  // No connection to the PC (or not signed in): play what's on the phone.
  window.goOffline = function(){
    document.getElementById('login').classList.add('hidden');
    showView('phone');
    setListMode(true);
    document.getElementById('libHint').textContent = 'NO CONNECTION TO THE PC — PLAYING SONGS SAVED ON THIS PHONE.';
  };

  // ---- VIDEO: stream a video from the PC and watch it on the phone ----
  // With ffmpeg on the PC the list says how each video plays (`play`): as it
  // is (seeks natively), or repackaged / converted while it streams. Those
  // streams can't seek, so this page's own bar restarts them at a new `t`.
  var VIDS = [];
  var lastVids = [];
  var currentVid = null;
  var vtarget = 'phone';      // where a tapped video plays: 'phone' | 'pc'
  var vid = document.getElementById('vid');
  var vwrap = document.getElementById('vwrap');
  var vbSeek = document.getElementById('vbSeek');
  var vs = null;              // loaded: { t, mode, base, pendingSeek, ready, stalls, lastPos, retries }
  var vSeeking = false;
  // Without ffmpeg on the PC, warn about formats a phone browser can't decode.
  var BAD_EXT = { '.mkv':1, '.mov':1, '.avi':1, '.wmv':1, '.flv':1, '.ts':1, '.mpg':1, '.mpeg':1 };
  function vfmt(s){ s=Math.max(0,Math.floor(s||0)); var h=Math.floor(s/3600), m=Math.floor(s%3600/60), r=s%60; return (h ? h+':'+(m<10?'0':'') : '')+m+':'+(r<10?'0':'')+r; }
  function vsize(b){ if(!b) return ''; if(b>=1e9) return (b/1e9).toFixed(1)+' GB'; if(b>=1e6) return Math.round(b/1e6)+' MB'; return Math.max(1,Math.round(b/1e3))+' KB'; }
  function loadVids(){
    fetch('/videos').then(function(r){ if(!r.ok) throw new Error('videos '+r.status); return r.json(); })
      .then(function(d){
        VIDS = Array.isArray(d) ? d : [];
        document.getElementById('vQual').style.display = VIDS.some(function(t){ return !!t.play; }) ? '' : 'none';
        renderVids();
      }).catch(function(){});
  }

  // ---- RESUME: where each video was left, kept on this phone ----
  function rKey(id){ return 'vpos:'+id; }
  function getResume(id){ try{ var v = JSON.parse(localStorage.getItem(rKey(id)) || 'null'); return v && v.t > 0 ? v : null; }catch(_){ return null; } }
  function clearResume(id){ try{ localStorage.removeItem(rKey(id)); }catch(_){} }
  var lastSave = 0;
  function saveResume(force){
    if(!vs || !vs.ready) return;
    var now = Date.now();
    if(!force && now - lastSave < 5000) return;
    lastSave = now;
    var t = vPos(), d = vDur();
    if(t < 10 || (d && t > d - 30)) clearResume(vs.t.id);   // barely started, or finished
    else try{ localStorage.setItem(rKey(vs.t.id), JSON.stringify({ t:Math.floor(t), d:Math.floor(d||0) })); }catch(_){}
  }

  window.renderVids = function(){
    var q = (document.getElementById('vq').value||'').toLowerCase();
    var ul = document.getElementById('vlib');
    var items = VIDS.filter(function(t){ return !q || (t.name||'').toLowerCase().indexOf(q)>=0; }).slice(0,300);
    lastVids = items;
    ul.innerHTML = '';
    if(!items.length){
      var none = document.createElement('li'); none.className = 'empty';
      none.textContent = VIDS.length ? 'NO VIDEO MATCHES THAT SEARCH.' : 'NO VIDEOS ON THE PC YET. ON THE PC: RIGHT-CLICK THE DESKTOP → IMPORT VIDEO FOLDER. THEY SHOW UP HERE BY THEMSELVES.';
      ul.appendChild(none);
    }
    items.forEach(function(t){
      var li = document.createElement('li');
      if(currentVid===t.id) li.className='playing';
      if(t.thumb){
        var img = document.createElement('img'); img.className = 'vthumb'; img.alt = ''; img.loading = 'lazy';
        img.onerror = function(){ img.style.visibility = 'hidden'; };
        img.src = '/vthumb/'+encodeURIComponent(t.id);
        li.appendChild(img);
      }
      var meta = document.createElement('div'); meta.className='meta';
      var n = document.createElement('div'); n.className='n'; n.textContent = t.name || 'UNKNOWN';
      var a = document.createElement('div'); a.className='a';
      var ext = (t.ext||'').replace('.','').toUpperCase();
      var warn = !t.play && BAD_EXT[t.ext];
      if(ext){
        var span = document.createElement('span');
        span.className = 'tag' + (warn ? ' warn' : '');
        span.textContent = warn ? ext+' · MAY NOT PLAY' : ext;
        a.appendChild(span);
      }
      var bits = [];
      if(t.size) bits.push(vsize(t.size));
      if(t.duration) bits.push(vfmt(t.duration));
      if(bits.length) a.appendChild(document.createTextNode((ext ? ' · ' : '') + bits.join(' · ')));
      var r = getResume(t.id), d = t.duration || (r && r.d);
      if(r){
        var rs = document.createElement('span'); rs.className = 'resume';
        rs.textContent = ' · ▶ ' + vfmt(r.t);
        a.appendChild(rs);
      }
      meta.appendChild(n); meta.appendChild(a);
      if(r && d){
        var bar = document.createElement('div'); bar.className = 'vprog';
        var fill = document.createElement('i'); fill.style.width = Math.min(100, r.t / d * 100).toFixed(1) + '%';
        bar.appendChild(fill); meta.appendChild(bar);
      }
      li.appendChild(meta);
      li.onclick = function(){ playVideo(t); };
      ul.appendChild(li);
    });
  };

  // How a video plays on this phone: as it is, or through ffmpeg on the PC.
  function vMode(t){
    if(!t.play) return 'direct';          // no ffmpeg on the PC: the file as it is
    return saverNow() ? 'saver' : t.play;  // direct | remux | convert
  }
  function vPos(){ return vs ? (vs.mode==='direct' ? vid.currentTime : vs.base + vid.currentTime) : 0; }
  function vDur(){
    if(!vs) return 0;
    if(vs.t.duration) return vs.t.duration;
    return vs.mode==='direct' && isFinite(vid.duration) ? vid.duration : 0;
  }
  function loadVideo(t, at, mode){
    mode = mode || vMode(t);
    at = Math.max(0, at || 0);
    var retries = vs && vs.t.id === t.id ? vs.retries : 0;
    vs = { t:t, mode:mode, base: mode==='direct' ? 0 : at, pendingSeek: mode==='direct' ? at : 0,
           ready:false, stalls:[], lastPos:at, retries:retries, seekAt:0 };
    vwrap.classList.toggle('stream', mode!=='direct');
    if(mode==='direct') vid.setAttribute('controls',''); else vid.removeAttribute('controls');
    var url = '/vstream/'+encodeURIComponent(t.id);
    if(mode!=='direct') url += '?mode='+mode + (at >= 1 ? '&t='+at.toFixed(1) : '');
    vid.src = url;
    var p = vid.play(); if(p && p.catch) p.catch(function(){});
    renderVBar();
  }
  function renderVHint(t, at){
    var hint = document.getElementById('vHint');
    hint.textContent = (t.name || '') + (at ? ' — PICKED UP AT ' + vfmt(at) : '');
    document.getElementById('vRestart').hidden = !at;
    document.getElementById('vActions').classList.add('show');
  }
  function playVideo(t){
    var r = getResume(t.id);
    if(vtarget==='pc'){ videoOnPc(t, r ? r.t : 0); return; }
    // Watching video and playing phone audio at once makes no sense — stop audio.
    try { audio.pause(); document.getElementById('pPlay').textContent='▶'; } catch(_){}
    saveResume(true);   // where the last one stopped
    currentVid = t.id;
    loadVideo(t, r ? r.t : 0);
    renderVHint(t, r ? r.t : 0);
    vwrap.scrollIntoView({ block:'start', behavior:'smooth' });
    renderVids();
  }
  // AUTO / ORIGINAL / DATA SAVER changed (by a tap or a weak signal): carry on
  // from the same spot in the new quality.
  function videoQualityChanged(){
    if(!vs || !vs.t.play) return;
    var m = vMode(vs.t);
    if(m === vs.mode) return;
    loadVideo(vs.t, vs.ready ? vPos() : vs.lastPos, m);
  }
  window.vStartOver = function(){
    if(!vs) return;
    clearResume(vs.t.id);
    if(vs.mode==='direct'){ vid.currentTime = 0; var p = vid.play(); if(p && p.catch) p.catch(function(){}); }
    else loadVideo(vs.t, 0, vs.mode);
    renderVHint(vs.t, 0);
    renderVids();
  };

  // ---- the bar for converted streams (they can't seek on their own) ----
  function renderVBar(){
    if(!vs || vs.mode==='direct') return;
    var d = vDur(), p = vPos();
    if(!vSeeking){
      vbSeek.value = d ? Math.min(1000, Math.round(p / d * 1000)) : 0;
      document.getElementById('vbCur').textContent = vfmt(p);
    }
    document.getElementById('vbDur').textContent = d ? vfmt(d) : '--:--';
    vbSeek.disabled = !d;
    document.getElementById('vbPlay').textContent = vid.paused ? '▶' : '⏸';
  }
  vbSeek.addEventListener('input', function(){ vSeeking = true; document.getElementById('vbCur').textContent = vfmt(vbSeek.value / 1000 * vDur()); });
  vbSeek.addEventListener('change', function(){
    vSeeking = false;
    var d = vDur();
    if(vs && d) loadVideo(vs.t, d * vbSeek.value / 1000, vs.mode);
  });
  window.vToggle = function(){
    if(vid.paused){ var p = vid.play(); if(p && p.catch) p.catch(function(){}); } else vid.pause();
  };
  vid.addEventListener('click', function(){ if(vs && vs.mode!=='direct') window.vToggle(); });
  window.vFull = function(){
    if(document.fullscreenElement){ document.exitFullscreen().catch(function(){}); return; }
    if(!vwrap.requestFullscreen) return;
    vwrap.requestFullscreen().then(function(){
      try { screen.orientation.lock('landscape').catch(function(){}); } catch(_){}
    }).catch(function(){});
  };

  // ---- PC SCREEN: the PC plays the video (needs a trusted phone) ----
  window.setVTarget = function(v){
    vtarget = v;
    renderTrust();
    if(v === 'pc' && ME.trusted === false) wakeTrust();
    document.getElementById('vtPhone').classList.toggle('active', v==='phone');
    document.getElementById('vtPc').classList.toggle('active', v==='pc');
    if(!vs) document.getElementById('vHint').textContent = v==='pc'
      ? 'Tap a video and it plays on the PC screen, from where you left off on this phone.'
      : 'Tap a video to stream it from the PC and watch it here. It picks up where you left off.';
  };
  function videoOnPc(t, at){
    window.cmd('playVideo', t.id, Math.floor(at || 0)).then(function(ok){
      if(!ok) return;
      document.getElementById('vPcName').textContent = t.name || 'VIDEO';
      document.getElementById('vPcNow').classList.add('show');
      toast('PLAYING ON THE PC' + (at >= 1 ? ' FROM ' + vfmt(at) : ''));
    });
  }
  window.vToPc = function(){
    if(!vs) return;
    var at = vs.ready ? vPos() : vs.lastPos;
    saveResume(true);
    vid.pause();
    videoOnPc(vs.t, at);
  };
  window.vPcStop = function(){
    window.cmd('videoStop');
    document.getElementById('vPcNow').classList.remove('show');
  };

  vid.addEventListener('loadedmetadata', function(){
    if(vs && vs.pendingSeek){ try{ vid.currentTime = vs.pendingSeek; }catch(_){} vs.pendingSeek = 0; }
  });
  vid.addEventListener('playing', function(){ if(vs){ vs.ready = true; vs.retries = 0; } renderVBar(); });
  vid.addEventListener('pause', function(){ saveResume(true); renderVBar(); });
  vid.addEventListener('seeking', function(){ if(vs) vs.seekAt = Date.now(); });
  vid.addEventListener('ended', function(){ if(vs) clearResume(vs.t.id); renderVids(); });
  // A movie can stream for an hour on one request, so ping from playback, not from requests.
  vid.addEventListener('timeupdate', function(){
    keepPcAwake(Date.now(), vid);
    if(vs && vs.ready){ vs.lastPos = vPos(); saveResume(false); }
    renderVBar();
  });
  window.addEventListener('pagehide', function(){ saveResume(true); });
  document.addEventListener('visibilitychange', function(){ if(document.hidden) saveResume(true); });
  // AUTO: three stalls within a minute (not right after a seek) → data saver.
  vid.addEventListener('waiting', function(){
    if(!vs || !vs.ready || !vs.t.play || vs.mode==='saver' || MODE!=='auto') return;
    var now = Date.now();
    if(now - vs.seekAt < 4000) return;
    vs.stalls = vs.stalls.filter(function(x){ return now - x < 60000; });
    vs.stalls.push(now);
    if(vs.stalls.length >= 3) weakSignal();   // switches this video too
  });
  vid.addEventListener('error', function(){
    if(!vs || !vid.getAttribute('src')) return;
    // A stream that dropped mid-way (long pause, signal gap): carry on from there.
    if(vs.mode!=='direct' && vs.ready && vs.retries < 2){ vs.retries++; loadVideo(vs.t, vs.lastPos, vs.mode); return; }
    // The phone couldn't decode a file the PC thought it could: convert it.
    if(vs.mode==='direct' && vs.t.play && vs.retries < 1){ vs.retries++; loadVideo(vs.t, vs.lastPos, 'convert'); return; }
    document.getElementById('vHint').innerHTML = !vs.t.play
      ? "<b style='color:#ff5555'>THIS FORMAT CAN'T PLAY ON YOUR PHONE.</b> Install ffmpeg on the PC and BRUTAL converts it while it streams."
      : "<b style='color:#ff5555'>THE PC COULDN'T CONVERT THIS VIDEO.</b> The file may be damaged.";
  });

  window.showView = function(v){
    if(v === 'remote' && ME.trusted === false) wakeTrust();
    document.getElementById('viewRemote').classList.toggle('active', v==='remote');
    document.getElementById('viewPhone').classList.toggle('active', v==='phone');
    document.getElementById('viewVideo').classList.toggle('active', v==='video');
    document.getElementById('tabRemote').classList.toggle('active', v==='remote');
    document.getElementById('tabPhone').classList.toggle('active', v==='phone');
    document.getElementById('tabVideo').classList.toggle('active', v==='video');
    // Leaving the video tab: pause playback so audio doesn't keep going unseen.
    if(v!=='video' && !vid.paused) vid.pause();
    if(v==='phone' && LIB.length===0) loadLib();
    if(v==='video') loadVids();   // always fresh: videos may have been added on the PC
  };

  document.getElementById('pin').addEventListener('keydown', function(e){ if(e.key==='Enter') window.doAuth(); });
  renderQuality();
  if(!CAN_SAVE){
    document.getElementById('listMode').style.display = 'none';
    if(location.protocol==='http:') document.getElementById('saveHint').style.display = '';
  }
  updateSaveBar();
  // Lets the bookmarked page open with no signal (https:// only).
  if(CAN_SAVE && 'serviceWorker' in navigator){ navigator.serviceWorker.register('/sw.js').catch(function(){}); }

  // ---------- INSTALL: the button shows unless this is already the installed app. Chrome only offers
  // its own dialog (beforeinstallprompt) after some use, and other browsers never do, so without it
  // the button shows the steps instead. Only the https:// address can be installed.
  var installEvt = null, installBtn = document.getElementById('installBtn');
  var standalone = (window.matchMedia && matchMedia('(display-mode: standalone)').matches) || navigator.standalone === true;
  if(!standalone) installBtn.classList.add('show');
  window.addEventListener('beforeinstallprompt', function(e){ e.preventDefault(); installEvt = e; });
  window.addEventListener('appinstalled', function(){ installEvt = null; installBtn.classList.remove('show'); toast('INSTALLED — OPEN BRUTAL FROM YOUR HOME SCREEN'); });
  function showInstallHelp(){
    // Firefox never fires beforeinstallprompt, and its menu wording differs by version.
    var ua = navigator.userAgent;
    var steps = !window.isSecureContext
      ? ['This address can\'t be installed.', 'On the PC, open BRUTAL Settings → phone remote.', 'Scan the <b>Away from home (Tailscale)</b> QR code.', 'Tap <b>INSTALL APP</b> on that page.']
      : /Firefox\//.test(ua)
      ? ['Tap Firefox\'s <b>⋮</b> menu (next to the address bar).', 'Tap <b>Add app to Home screen</b>. It may say <b>Install</b> or <b>Add to Home screen</b>.', 'Tap <b>Add</b>.']
      : /Chrome\//.test(ua) && !/SamsungBrowser|Edg|OPR/.test(ua)
      ? ['Tap Chrome\'s <b>⋮</b> menu (top right).', 'Tap <b>Add to home screen</b> or <b>Install app</b>.', 'Choose <b>Install</b>.']
      : ['Open your browser\'s menu.', 'Tap <b>Install</b> or <b>Add to Home screen</b>.', 'Confirm.'];
    document.getElementById('installSteps').innerHTML = steps.map(function(t){ return '<li>'+t+'</li>'; }).join('');
    document.getElementById('installHelp').classList.add('show');
  }
  installBtn.addEventListener('click', function(){
    if(!installEvt){ showInstallHelp(); return; }
    var e = installEvt; installEvt = null;   // a prompt can only be shown once
    e.prompt();
    e.userChoice.then(function(c){ if(c && c.outcome === 'accepted') installBtn.classList.remove('show'); }).catch(function(){});
  });
  document.getElementById('installOk').addEventListener('click', function(){ document.getElementById('installHelp').classList.remove('show'); });
  boot();
})();
</script>
</body>
</html>"####;

/// Service worker: keeps the page shell so a bookmarked https:// page opens
/// with no signal. Songs saved for offline live in Cache Storage, written and
/// read by the page itself; the worker only answers navigations.
pub const SERVICE_WORKER: &str = r####"const SHELL = 'brutal-shell-v1';
self.addEventListener('install', function(e){
  e.waitUntil(caches.open(SHELL).then(function(c){ return c.add('/'); }).then(function(){ return self.skipWaiting(); }));
});
self.addEventListener('activate', function(e){ e.waitUntil(self.clients.claim()); });
self.addEventListener('fetch', function(e){
  var req = e.request;
  if(req.method !== 'GET') return;
  var u = new URL(req.url);
  if(u.origin !== location.origin) return;
  if(req.mode !== 'navigate' && u.pathname !== '/') return;
  // Network first (fresh page when there is signal), the saved shell after 4 s
  // or on failure, so a dead gym connection still opens the player.
  e.respondWith(new Promise(function(resolve){
    var done = false;
    function fromCache(){ caches.match('/').then(function(r){ if(!done && r){ done = true; resolve(r); } }); }
    var timer = setTimeout(fromCache, 4000);
    fetch(req).then(function(r){
      clearTimeout(timer);
      if(r.ok){ var copy = r.clone(); caches.open(SHELL).then(function(c){ c.put('/', copy); }); }
      if(!done){ done = true; resolve(r); }
    }).catch(function(){
      clearTimeout(timer);
      caches.match('/').then(function(r){ if(!done){ done = true; resolve(r || Response.error()); } });
    });
  }));
});"####;

/// Makes the https:// page installable as an app (Chrome's "Install app").
/// Served without auth: Chrome fetches the manifest and icons without cookies.
pub const MANIFEST: &str = r####"{
  "id": "/",
  "name": "BRUTAL",
  "short_name": "BRUTAL",
  "description": "Your BRUTAL music library, streamed from your PC.",
  "start_url": "/",
  "scope": "/",
  "display": "standalone",
  "background_color": "#0a0a0a",
  "theme_color": "#0a0a0a",
  "icons": [
    { "src": "/icon-192.png", "sizes": "192x192", "type": "image/png", "purpose": "any" },
    { "src": "/icon-512.png", "sizes": "512x512", "type": "image/png", "purpose": "any" },
    { "src": "/icon-maskable.png", "sizes": "512x512", "type": "image/png", "purpose": "maskable" }
  ]
}"####;

/// BRUTAL's app icon at phone sizes; the maskable one keeps the glyph inside
/// the middle 80% that Android launchers crop to.
pub const ICON_192: &[u8] = include_bytes!("icons/phone-192.png");
pub const ICON_512: &[u8] = include_bytes!("icons/phone-512.png");
pub const ICON_MASKABLE: &[u8] = include_bytes!("icons/phone-maskable-512.png");
