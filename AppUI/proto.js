/* sonvel UI prototype interactions — vanilla JS, no dependencies */
(function () {
  'use strict';

  var $ = function (sel, root) { return (root || document).querySelector(sel); };
  var $$ = function (sel, root) { return Array.prototype.slice.call((root || document).querySelectorAll(sel)); };
  var store = {
    get: function (k, d) { try { var v = localStorage.getItem('sonvel-proto:' + k); return v === null ? d : v; } catch (e) { return d; } },
    set: function (k, v) { try { localStorage.setItem('sonvel-proto:' + k, v); } catch (e) { /* file:// or privacy mode */ } }
  };

  /* ------------------------------ Theme ------------------------------ */
  var root = document.documentElement;
  var ACCENTS = {
    lime:   { dark: ['#D6F26B', '#E2F88B', '#13180A', '#D6F26B', 'rgba(214,242,107,.115)', 'rgba(214,242,107,.45)', 'rgba(214,242,107,.16)'],
              light: ['#5F8F0F', '#6EA114', '#FFFFFF', '#4C7608', 'rgba(95,143,15,.12)', 'rgba(95,143,15,.5)', 'rgba(95,143,15,.14)'] },
    amber:  { dark: ['#FFB35C', '#FFC57D', '#1E1305', '#FFB35C', 'rgba(255,179,92,.12)', 'rgba(255,179,92,.46)', 'rgba(255,179,92,.15)'],
              light: ['#B56408', '#C97416', '#FFFFFF', '#99550A', 'rgba(181,100,8,.12)', 'rgba(181,100,8,.48)', 'rgba(181,100,8,.13)'] },
    sky:    { dark: ['#74C8FF', '#93D6FF', '#061521', '#74C8FF', 'rgba(116,200,255,.12)', 'rgba(116,200,255,.46)', 'rgba(116,200,255,.15)'],
              light: ['#1F6FB2', '#2A80C6', '#FFFFFF', '#195C95', 'rgba(31,111,178,.11)', 'rgba(31,111,178,.46)', 'rgba(31,111,178,.13)'] },
    violet: { dark: ['#B79CFF', '#C9B4FF', '#120A24', '#B79CFF', 'rgba(183,156,255,.13)', 'rgba(183,156,255,.46)', 'rgba(183,156,255,.16)'],
              light: ['#6A49C2', '#7B5BD1', '#FFFFFF', '#5638A8', 'rgba(106,73,194,.11)', 'rgba(106,73,194,.46)', 'rgba(106,73,194,.13)'] },
    rose:   { dark: ['#FF8FA3', '#FFA6B7', '#210810', '#FF8FA3', 'rgba(255,143,163,.12)', 'rgba(255,143,163,.46)', 'rgba(255,143,163,.15)'],
              light: ['#C23A5C', '#D04A6B', '#FFFFFF', '#A62E4D', 'rgba(194,58,92,.11)', 'rgba(194,58,92,.46)', 'rgba(194,58,92,.13)'] }
  };

  function applyAccent(name) {
    if (!ACCENTS[name]) return;
    var theme = root.dataset.theme === 'light' ? 'light' : 'dark';
    var c = ACCENTS[name][theme];
    var names = ['--accent', '--accent-hover', '--on-accent', '--accent-text', '--accent-soft', '--accent-line', '--accent-ring'];
    names.forEach(function (n, i) { root.style.setProperty(n, c[i]); });
    store.set('accent', name);
    $$('.swatch[data-accent]').forEach(function (s) {
      s.classList.toggle('active', s.dataset.accent === name);
    });
  }

  function setTheme(theme) {
    root.dataset.theme = theme;
    store.set('theme', theme);
    $$('[data-theme-toggle]').forEach(function (btn) {
      var use = btn.querySelector('use');
      if (use) use.setAttribute('href', theme === 'light' ? '#i-moon' : '#i-sun');
      btn.setAttribute('title', theme === 'light' ? '切换到深色' : '切换到浅色');
      btn.setAttribute('aria-label', btn.getAttribute('title'));
    });
    $$('[data-theme-card]').forEach(function (card) {
      card.classList.toggle('active', card.dataset.themeCard === theme);
    });
    var accent = store.get('accent', 'lime');
    if (ACCENTS[accent]) applyAccent(accent);
  }

  function initTheme() {
    var saved = store.get('theme', null);
    setTheme(saved === 'light' ? 'light' : 'dark');
  }

  /* ------------------------------ Toast ------------------------------ */
  function toast(message, icon) {
    var stack = $('#toastStack');
    if (!stack) return;
    var t = document.createElement('div');
    t.className = 'toast';
    t.innerHTML = '<svg class="ic"><use href="#' + (icon || 'i-info') + '"></use></svg><span></span>';
    t.querySelector('span').textContent = message;
    stack.appendChild(t);
    window.setTimeout(function () {
      t.style.transition = 'opacity .16s, transform .16s';
      t.style.opacity = '0';
      t.style.transform = 'translateY(4px)';
      window.setTimeout(function () { if (t.parentNode) t.parentNode.removeChild(t); }, 180);
    }, 1700);
  }

  /* --------------------------- Player state --------------------------- */
  var state = { playing: true, time: 84, duration: 222 };

  function fmt(sec) {
    sec = Math.max(0, Math.round(sec));
    var m = Math.floor(sec / 60);
    var s = sec % 60;
    return m + ':' + (s < 10 ? '0' : '') + s;
  }

  function syncTransport() {
    $$('.pb-play use, .np-play use').forEach(function (u) {
      u.setAttribute('href', '#' + (state.playing ? 'i-pause' : 'i-play'));
    });
    $$('.eq-bars').forEach(function (b) { b.classList.toggle('paused', !state.playing); });
    $$('.np-art-wrap').forEach(function (w) { w.classList.toggle('paused', !state.playing); });
    var pct = Math.min(100, (state.time / state.duration) * 100);
    var pctS = pct.toFixed(2) + '%';
    $$('.pb-progress .range, .np-progress .range').forEach(function (r) {
      r.value = String(Math.round(pct));
      r.style.setProperty('--pct', pctS);
      if (!r.dataset.bound) {
        r.dataset.bound = '1';
        r.addEventListener('input', function () {
          state.time = (Number(r.value) / 100) * state.duration;
          syncTransport();
          syncLyrics();
        });
      }
    });
    $$('.pb-cur').forEach(function (e) { e.textContent = fmt(state.time); });
    $$('.pb-dur').forEach(function (e) { e.textContent = fmt(state.duration); });
    $$('.np-cur').forEach(function (e) { e.textContent = fmt(state.time); });
    $$('.np-dur').forEach(function (e) { e.textContent = fmt(state.duration); });
  }

  function togglePlay() {
    state.playing = !state.playing;
    syncTransport();
  }

  /* ------------------------------ Queue ------------------------------- */
  function setQueue(open) {
    var drawer = $('#queueDrawer');
    var scrim = $('#scrim');
    if (!drawer) return;
    drawer.classList.toggle('open', open);
    if (scrim) scrim.classList.toggle('open', open);
    $$('.queue-btn').forEach(function (b) { b.classList.toggle('active', open); });
  }

  /* ---------------------------- Context menu -------------------------- */
  var ctx = null;
  function hideCtx() { if (ctx) ctx.classList.remove('open'); }
  function showCtx(x, y) {
    if (!ctx) return;
    ctx.classList.add('open');
    var w = 228, h = ctx.offsetHeight || 300;
    var vw = window.innerWidth, vh = window.innerHeight;
    ctx.style.left = Math.max(8, Math.min(x, vw - w - 8)) + 'px';
    ctx.style.top = Math.max(8, Math.min(y, vh - h - 8)) + 'px';
  }

  /* ------------------------------ Modal ------------------------------- */
  function setModal(open) {
    var m = $('#importModal');
    if (!m) return;
    m.classList.toggle('open', open);
  }

  /* --------------------------- Lyrics sync ---------------------------- */
  function syncLyrics() {
    var container = $('.np-lyrics');
    if (!container) return;
    var lines = $$('.lyric-line', container);
    if (!lines.length) return;
    var active = 0;
    for (var i = 0; i < lines.length; i++) {
      var s = Number(lines[i].dataset.start || 0);
      if (s <= state.time) active = i; else break;
    }
    var frac = 0;
    var start = Number(lines[active].dataset.start || 0);
    var end = Number(lines[active].dataset.end || state.duration);
    if (end > start) frac = Math.min(1, Math.max(0, (state.time - start) / (end - start)));

    lines.forEach(function (line, idx) {
      line.classList.remove('active', 'passed');
      if (idx < active) line.classList.add('passed');
      if (idx === active) line.classList.add('active');
      var words = $$('.w', line);
      if (idx === active) {
        var now = Math.min(words.length - 1, Math.floor(frac * words.length));
        words.forEach(function (w, wi) {
          w.classList.remove('done', 'now', 'todo');
          w.classList.add(wi < now ? 'done' : (wi === now ? 'now' : 'todo'));
        });
      } else {
        words.forEach(function (w) { w.classList.remove('done', 'now', 'todo'); });
      }
    });

    var activeEl = lines[active];
    if (!container.dataset.userScrolling && activeEl) {
      var cr = container.getBoundingClientRect();
      var lr = activeEl.getBoundingClientRect();
      var delta = (lr.top - cr.top) - container.clientHeight * 0.42;
      if (Math.abs(delta) > 6) {
        container.scrollTo({ top: Math.max(0, container.scrollTop + delta), behavior: 'smooth' });
      }
    }
  }

  /* ------------------------ Now playing extras ------------------------ */
  function initNowPlaying() {
    var np = $('.np');
    if (!np) return;
    var artWrap = $('.np-art-wrap');
    var cover = $('.np-cover');
    if (artWrap && cover) {
      artWrap.addEventListener('mousemove', function (e) {
        if (cover.classList.contains('spin')) return;
        var r = artWrap.getBoundingClientRect();
        var dx = (e.clientX - r.left) / r.width - 0.5;
        var dy = (e.clientY - r.top) / r.height - 0.5;
        cover.style.transform = 'translate(' + (dx * 10).toFixed(1) + 'px,' + (dy * 10).toFixed(1) + 'px) rotate(' + (dx * 3.2).toFixed(2) + 'deg) scale(1.015)';
      });
      artWrap.addEventListener('mouseleave', function () {
        cover.style.transform = '';
      });
    }

    var lyrics = $('.np-lyrics');
    if (lyrics) {
      var scrollTimer = null;
      lyrics.addEventListener('scroll', function () {
        lyrics.dataset.userScrolling = '1';
        window.clearTimeout(scrollTimer);
        scrollTimer = window.setTimeout(function () { delete lyrics.dataset.userScrolling; }, 2400);
      }, { passive: true });
      $$('.lyric-line', lyrics).forEach(function (line) {
        line.addEventListener('click', function () {
          state.time = Number(line.dataset.start || 0);
          syncTransport();
          syncLyrics();
        });
      });
    }

    /* bottom-right dock: immersive page settings, layout modes and spin */
    var menuBtn = $('#npSettingsBtn');
    var menu = $('#npMenu');
    function closeNpMenu() {
      if (menu) menu.classList.remove('open');
      if (menuBtn) menuBtn.classList.remove('active');
    }
    function setNpLayout(mode) {
      np.classList.remove('layout-cover', 'layout-lyrics');
      if (mode === 'cover') np.classList.add('layout-cover');
      if (mode === 'lyrics') np.classList.add('layout-lyrics');
      $$('[data-np-layout]').forEach(function (b) {
        b.classList.toggle('active', b.dataset.npLayout === mode);
      });
    }
    if (menuBtn && menu) {
      menuBtn.addEventListener('click', function (e) {
        e.stopPropagation();
        var open = menu.classList.toggle('open');
        menuBtn.classList.toggle('active', open);
      });
      document.addEventListener('click', function (e) {
        if (menu.classList.contains('open') && !menu.contains(e.target) && !menuBtn.contains(e.target)) closeNpMenu();
      });
      menu.addEventListener('click', function (e) { e.stopPropagation(); });
      $$('[data-np-layout]', menu).forEach(function (btn) {
        btn.addEventListener('click', function () {
          var mode = btn.dataset.npLayout;
          var label = btn.dataset.label || btn.textContent.trim();
          setNpLayout(mode);
          closeNpMenu();
          toast('沉浸页布局：' + label, mode === 'cover' ? 'i-image' : (mode === 'lyrics' ? 'i-type' : 'i-layout'));
        });
      });
    }
    document.addEventListener('keydown', function (e) { if (e.key === 'Escape') closeNpMenu(); });

    var spinSwitch = $('[data-np-spin]');
    if (spinSwitch && cover) {
      spinSwitch.addEventListener('click', function () {
        var on = spinSwitch.classList.toggle('on');
        cover.classList.toggle('spin', on);
        cover.style.transform = '';
        toast(on ? '封面旋转已开启' : '封面旋转已关闭', 'i-disc');
      });
    }

    var fullBtn = $('[data-action="fullscreen"]');
    if (fullBtn) {
      fullBtn.addEventListener('click', function () {
        if (document.fullscreenElement) {
          document.exitFullscreen && document.exitFullscreen();
        } else if (document.documentElement.requestFullscreen) {
          document.documentElement.requestFullscreen().catch(function () {});
        }
        toast('沉浸模式：原型中仅做提示', 'i-expand');
      });
    }

    var sizeRange = $('#lyricSize');
    if (sizeRange) {
      var applySize = function () {
        if (lyrics) lyrics.style.setProperty('--lyric-size', sizeRange.value + 'px');
        var out = $('#lyricSizeVal');
        if (out) out.textContent = sizeRange.value + ' px';
      };
      sizeRange.addEventListener('input', applySize);
      applySize();
    }
    var spacingRange = $('#lyricSpacing');
    if (spacingRange) {
      var applySpacing = function () {
        var out = $('#lyricSpacingVal');
        if (out) out.textContent = Number(spacingRange.value).toFixed(1) + '×';
        if (lyrics) lyrics.style.setProperty('--lyric-gap', spacingRange.value);
      };
      spacingRange.addEventListener('input', applySpacing);
      applySpacing();
    }
    $$('[data-lyric-align]').forEach(function (btn) {
      btn.addEventListener('click', function () {
        $$('[data-lyric-align]').forEach(function (b) { b.classList.remove('active'); });
        btn.classList.add('active');
        if (lyrics) lyrics.style.textAlign = btn.dataset.lyricAlign === 'center' ? 'center' : 'left';
      });
    });
    $$('[data-lyric-toggle]').forEach(function (sw) {
      sw.addEventListener('click', function () {
        var on = sw.classList.toggle('on');
        var kind = sw.dataset.lyricToggle;
        if (kind === 'trans' && lyrics) lyrics.classList.toggle('hide-trans', !on);
        if (kind === 'romaji' && lyrics) lyrics.classList.toggle('show-romaji', on);
      });
    });
    $$('[data-lyric-color]').forEach(function (sw) {
      sw.addEventListener('click', function () {
        $$('[data-lyric-color]').forEach(function (s) { s.classList.remove('active'); });
        sw.classList.add('active');
        if (lyrics) lyrics.style.setProperty('--np-accent', sw.dataset.lyricColor);
        np.style.setProperty('--np-accent', sw.dataset.lyricColor);
      });
    });
  }

  /* --------------------------- Settings page -------------------------- */
  var EQ_DEFAULT = [0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
  var EQ_PRESETS = {
    flat: [0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    pop: [-1, 1, 3, 4, 2, 0, -1, -1, 1, 2],
    rock: [4, 3, 1, -1, -2, -1, 1, 3, 4, 4],
    vocal: [-2, -1, 0, 2, 4, 4, 3, 1, 0, -1],
    bass: [7, 6, 4, 2, 0, 0, -1, -1, 0, 1],
    night: [-3, -2, 0, 1, 2, 2, 1, 0, -1, -2]
  };

  function setEqBand(track, value) {
    value = Math.max(-12, Math.min(12, Math.round(value * 2) / 2));
    track.dataset.value = String(value);
    var pos = ((12 - value) / 24) * 100;
    var fill = $('.eq-fill', track);
    var thumb = $('.eq-thumb', track);
    if (fill) {
      var top = Math.min(50, pos), height = Math.abs(50 - pos);
      fill.style.top = top + '%';
      fill.style.height = height + '%';
    }
    if (thumb) thumb.style.top = pos + '%';
    var band = track.closest('.eq-band');
    if (band) {
      var out = $('.eq-val', band);
      if (out) out.textContent = (value > 0 ? '+' : '') + value.toFixed(0);
    }
  }

  function initEq() {
    var tracks = $$('.eq-track');
    if (!tracks.length) return;
    tracks.forEach(function (track) {
      setEqBand(track, Number(track.dataset.value || 0));
      var dragging = false;
      var update = function (e) {
        var r = track.getBoundingClientRect();
        var ratio = (e.clientY - r.top) / r.height;
        var v = 12 - ratio * 24;
        setEqBand(track, v);
      };
      track.addEventListener('pointerdown', function (e) {
        dragging = true;
        track.setPointerCapture && track.setPointerCapture(e.pointerId);
        update(e);
        e.preventDefault();
      });
      track.addEventListener('pointermove', function (e) { if (dragging) update(e); });
      track.addEventListener('pointerup', function () { dragging = false; });
      track.addEventListener('pointercancel', function () { dragging = false; });
      track.addEventListener('dblclick', function () { setEqBand(track, 0); });
    });
    $$('[data-eq-preset]').forEach(function (btn) {
      btn.addEventListener('click', function () {
        var preset = EQ_PRESETS[btn.dataset.eqPreset] || EQ_DEFAULT;
        tracks.forEach(function (track, i) { setEqBand(track, preset[i] || 0); });
        $$('[data-eq-preset]').forEach(function (b) { b.classList.remove('active'); });
        btn.classList.add('active');
        toast('已应用均衡器预设：' + btn.textContent.trim(), 'i-sliders');
      });
    });
  }

  function initRanges() {
    $$('input.range').forEach(function (r) {
      var update = function () {
        var min = Number(r.min || 0), max = Number(r.max || 100), val = Number(r.value);
        var pct = max > min ? ((val - min) / (max - min)) * 100 : 0;
        r.style.setProperty('--pct', pct.toFixed(2) + '%');
        var outSel = r.dataset.out;
        if (outSel) {
          var out = document.querySelector(outSel);
          if (out) out.textContent = (r.dataset.fmt || '').replace('{v}', r.value);
        }
      };
      r.addEventListener('input', update);
      update();
    });
  }

  function initSettings() {
    var settings = $('.settings-layout');
    if (!settings) {
      initEq();
      initRanges();
      return;
    }

    var items = $$('.set-item');
    var panels = $$('.set-panel');
    items.forEach(function (item) {
      item.addEventListener('click', function () {
        var target = item.dataset.set;
        items.forEach(function (i) { i.classList.toggle('active', i === item); });
        panels.forEach(function (p) { p.classList.toggle('active', p.dataset.panel === target); });
        var scroller = $('.main');
        if (scroller) scroller.scrollTo({ top: 0, behavior: 'smooth' });
      });
    });

    initEq();
    initRanges();

    $$('[data-theme-card]').forEach(function (card) {
      card.addEventListener('click', function () {
        setTheme(card.dataset.themeCard);
        toast(card.dataset.themeCard === 'light' ? '已切换到浅色主题' : '已切换到深色主题', card.dataset.themeCard === 'light' ? 'i-sun' : 'i-moon');
      });
    });
    $$('.swatch[data-accent]').forEach(function (sw) {
      sw.addEventListener('click', function () {
        applyAccent(sw.dataset.accent);
        toast('强调色已更新', 'i-palette');
      });
    });
    $$('.swatch.add').forEach(function (sw) {
      sw.addEventListener('click', function () { toast('自定义取色器（gpui-component color_picker）', 'i-palette'); });
    });

    $$('[data-choice-group]').forEach(function (group) {
      var cards = $$('.choice-card', group);
      cards.forEach(function (card) {
        card.addEventListener('click', function () {
          cards.forEach(function (c) { c.classList.toggle('active', c === card); });
        });
      });
    });

    $$('.tool-tabs button').forEach(function (btn) {
      btn.addEventListener('click', function () {
        var group = btn.closest('.tool-tabs');
        $$('button', group).forEach(function (b) { b.classList.remove('active'); });
        btn.classList.add('active');
        var target = btn.dataset.tool;
        $$('[data-tool-panel]').forEach(function (p) { p.classList.toggle('active', p.dataset.toolPanel === target); });
      });
    });

    $$('[data-action="clear-cache"]').forEach(function (b) {
      b.addEventListener('click', function () { toast('已清除缩略图与封面缓存（12.4 MB）', 'i-check'); });
    });
    $$('[data-action="reset-data"]').forEach(function (b) {
      b.addEventListener('click', function () { toast('重置数据需要二次确认', 'i-alert'); });
    });
  }

  /* ------------------------------ Library ----------------------------- */
  function initLibrary() {
    var lib = $('#libraryViews');
    if (!lib) return;
    var tabs = $$('[data-lib-tab]');
    var views = $$('.lib-view', lib);
    var navLinks = $$('.sidebar .nav-item[data-nav]');
    function activate(name) {
      if (!tabs.some(function (t) { return t.dataset.libTab === name; })) name = 'albums';
      tabs.forEach(function (t) { t.classList.toggle('active', t.dataset.libTab === name); });
      views.forEach(function (v) { v.classList.toggle('active', v.dataset.view === name); });
      navLinks.forEach(function (a) { a.classList.toggle('active', a.dataset.nav === name); });
      $$('.sidebar .pl-item').forEach(function (a) { a.classList.remove('active'); });
    }
    tabs.forEach(function (tab) {
      tab.addEventListener('click', function () {
        activate(tab.dataset.libTab);
        if (window.history && history.replaceState) history.replaceState(null, '', '#' + tab.dataset.libTab);
      });
    });
    activate((window.location.hash || '#albums').replace('#', ''));
    window.addEventListener('hashchange', function () {
      activate((window.location.hash || '#albums').replace('#', ''));
    });
    $$('.chip-row .chip, .toolbar .chip').forEach(function (c) {
      if (c.dataset.noToggle) return;
      c.addEventListener('click', function () {
        var row = c.closest('.chip-row') || c.closest('.toolbar');
        if (!row) return;
        $$('.chip', row).forEach(function (x) {
          if (x.dataset.group === c.dataset.group || (!x.dataset.group && !c.dataset.group)) x.classList.remove('active');
        });
        c.classList.add('active');
      });
    });
  }

  /* ------------------------------ Playlist ---------------------------- */
  function initPlaylist() {
    var filter = $('#plFilter');
    if (filter) {
      var rows = $$('.pl-table .trow');
      filter.addEventListener('input', function () {
        var q = filter.value.trim().toLowerCase();
        rows.forEach(function (row) {
          var text = row.textContent.toLowerCase();
          row.style.display = !q || text.indexOf(q) !== -1 ? '' : 'none';
        });
      });
    }
    $$('[data-action="import-playlist"]').forEach(function (b) {
      b.addEventListener('click', function () { setModal(true); });
    });
    $$('[data-action="close-import"]').forEach(function (b) {
      b.addEventListener('click', function () { setModal(false); });
    });
    var modal = $('#importModal');
    if (modal) {
      modal.addEventListener('click', function (e) { if (e.target === modal) setModal(false); });
    }
    $$('[data-action="start-import"]').forEach(function (b) {
      b.addEventListener('click', function () {
        setModal(false);
        toast('已导入 28 首歌曲 · 24 首匹配成功', 'i-check-circle');
      });
    });
  }

  /* ---------------------------- Global init --------------------------- */
  function initGlobal() {
    initTheme();
    $$('[data-theme-toggle]').forEach(function (btn) {
      btn.addEventListener('click', function () {
        setTheme(root.dataset.theme === 'light' ? 'dark' : 'light');
      });
    });
    $$('[data-action="window"]').forEach(function (btn) {
      btn.addEventListener('click', function () { toast('原型演示：窗口按钮仅作外观展示', 'i-info'); });
    });
    $$('.switch').forEach(function (sw) {
      if (sw.dataset.lyricToggle || sw.hasAttribute('data-np-spin')) return;
      sw.addEventListener('click', function () { sw.classList.toggle('on'); });
    });
    $$('.checkbox').forEach(function (cb) {
      cb.addEventListener('click', function (e) {
        e.preventDefault();
        e.stopPropagation();
        cb.classList.toggle('on');
      });
    });
    $$('[data-action="play-all"]').forEach(function (btn) {
      btn.addEventListener('click', function () { state.time = 0; state.playing = true; syncTransport(); syncLyrics(); toast('正在播放全部歌曲', 'i-play'); });
    });
    $$('[data-action="shuffle-all"]').forEach(function (btn) {
      btn.addEventListener('click', function () { state.time = 0; state.playing = true; syncTransport(); syncLyrics(); toast('已开启随机播放', 'i-shuffle'); });
    });

    /* transport */
    $$('.pb-play, .np-play').forEach(function (btn) { btn.addEventListener('click', togglePlay); });
    $$('[data-action="prev"]').forEach(function (b) {
      b.addEventListener('click', function () { state.time = 0; syncTransport(); syncLyrics(); toast('上一首', 'i-prev'); });
    });
    $$('[data-action="next"]').forEach(function (b) {
      b.addEventListener('click', function () { state.time = 0; syncTransport(); syncLyrics(); toast('下一首', 'i-next'); });
    });
    $$('[data-action="mode"]').forEach(function (btn) {
      var modes = [
        { icon: 'i-repeat', label: '顺序循环' },
        { icon: 'i-repeat', label: '单曲循环', badge: '1' },
        { icon: 'i-shuffle', label: '随机播放' }
      ];
      var idx = 0;
      btn.addEventListener('click', function () {
        idx = (idx + 1) % modes.length;
        var m = modes[idx];
        var use = btn.querySelector('use');
        if (use) use.setAttribute('href', '#' + m.icon);
        var dot = btn.querySelector('.badge-dot');
        if (dot) dot.style.display = m.badge ? 'flex' : 'none';
        btn.setAttribute('title', m.label);
        toast(m.label, m.icon);
      });
    });
    $$('[data-action="heart"]').forEach(function (btn) {
      btn.addEventListener('click', function () {
        var on = btn.classList.toggle('liked');
        btn.classList.toggle('active', on);
        toast(on ? '已添加到我的收藏' : '已取消收藏', 'i-heart');
      });
    });
    $$('[data-action="volume-mute"]').forEach(function (btn) {
      btn.addEventListener('click', function () {
        var use = btn.querySelector('use');
        var muted = btn.dataset.muted === '1';
        btn.dataset.muted = muted ? '0' : '1';
        if (use) use.setAttribute('href', muted ? '#i-volume' : '#i-volume-x');
        toast(muted ? '已取消静音' : '已静音', muted ? 'i-volume' : 'i-volume-x');
      });
    });
    $$('input[data-volume]').forEach(function (r) {
      var update = function () {
        r.style.setProperty('--pct', r.value + '%');
      };
      r.addEventListener('input', update);
      update();
    });

    /* queue */
    $$('[data-action="toggle-queue"]').forEach(function (b) {
      b.addEventListener('click', function () {
        var drawer = $('#queueDrawer');
        setQueue(drawer ? !drawer.classList.contains('open') : false);
      });
    });
    var scrim = $('#scrim');
    if (scrim) scrim.addEventListener('click', function () { setQueue(false); setModal(false); });
    var qClose = $('[data-action="close-queue"]');
    if (qClose) qClose.addEventListener('click', function () { setQueue(false); });
    $$('.q-row').forEach(function (row) {
      row.addEventListener('click', function (e) {
        if (e.target.closest('.q-rm')) {
          row.style.display = 'none';
          toast('已从队列移除', 'i-minus');
          return;
        }
        $$('.q-row').forEach(function (r) { r.classList.remove('current'); });
        row.classList.add('current');
        var name = row.dataset.title || '';
        $$('.pb-title, .np-title').forEach(function (e) { e.textContent = name; });
        state.time = 0;
        state.playing = true;
        syncTransport();
        syncLyrics();
        toast('正在播放：' + name, 'i-play');
      });
    });
    $$('[data-action="clear-queue"]').forEach(function (b) {
      b.addEventListener('click', function () {
        $$('.q-row:not(.current)').forEach(function (r) { r.style.display = 'none'; });
        toast('已清空待播队列', 'i-check');
      });
    });
    $$('[data-action="save-queue"]').forEach(function (b) {
      b.addEventListener('click', function () { toast('队列已保存为歌单', 'i-check-circle'); });
    });

    /* track rows */
    var rows = $$('.trow[data-title]');
    function playRow(row) {
      rows.forEach(function (r) { r.classList.remove('playing'); });
      row.classList.add('playing');
      $$('.pb-title, .np-title').forEach(function (e) { e.textContent = row.dataset.title || ''; });
      $$('.pb-artist, .np-artist').forEach(function (e) { e.textContent = row.dataset.artist || ''; });
      var srcCover = row.querySelector('.cover');
      $$('.pb-cover-wrap .cover').forEach(function (c) {
        if (!srcCover) return;
        c.className = srcCover.className;
        c.setAttribute('data-glyph', srcCover.dataset.glyph || '');
      });
      state.time = 0;
      state.playing = true;
      syncTransport();
      syncLyrics();
    }
    rows.forEach(function (row) {
      row.addEventListener('dblclick', function () { playRow(row); });
      row.addEventListener('click', function (e) {
        if (e.target.closest('.heart-btn')) {
          e.target.closest('.heart-btn').classList.toggle('liked');
          return;
        }
        if (e.target.closest('.idx-play')) { playRow(row); return; }
        if (e.target.closest('[data-action="track-more"]')) return;
      });
      row.addEventListener('contextmenu', function (e) {
        e.preventDefault();
        showCtx(e.clientX, e.clientY);
      });
    });
    $$('[data-action="track-more"]').forEach(function (btn) {
      btn.addEventListener('click', function (e) {
        e.stopPropagation();
        var r = btn.getBoundingClientRect();
        showCtx(r.left - 196, r.bottom + 4);
      });
    });

    ctx = $('#ctxMenu');
    if (ctx) {
      $$('.ctx-item', ctx).forEach(function (item) {
        item.addEventListener('click', function () {
          hideCtx();
          toast(item.dataset.toast || '已执行操作', item.dataset.icon || 'i-check');
        });
      });
    }
    document.addEventListener('click', function (e) {
      if (ctx && ctx.classList.contains('open') && !ctx.contains(e.target)) hideCtx();
    });
    document.addEventListener('keydown', function (e) {
      if (e.key === 'Escape') { hideCtx(); setQueue(false); setModal(false); }
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'k') {
        var si = $('.search input');
        if (si) { e.preventDefault(); si.focus(); }
      }
    });

    /* search enter */
    $$('.search input').forEach(function (input) {
      input.addEventListener('keydown', function (e) {
        if (e.key === 'Enter' && input.value.trim()) {
          toast('搜索：' + input.value.trim(), 'i-search');
        }
      });
    });

    /* generic data-toast */
    $$('[data-toast]').forEach(function (el) {
      el.addEventListener('click', function (e) {
        if (e.target.closest('.no-toast')) return;
        if (el.tagName === 'A') e.preventDefault();
        toast(el.dataset.toast, el.dataset.icon || 'i-check');
      });
    });

    /* clickable covers / cards with toast */
    $$('[data-card-toast]').forEach(function (el) {
      el.addEventListener('click', function (e) {
        if (e.target.closest('.play-fab')) { e.preventDefault(); e.stopPropagation(); toast(el.dataset.cardToast + ' · 开始播放', 'i-play'); return; }
        toast(el.dataset.cardToast, 'i-disc');
      });
    });
    /* cards that open a detail page (keeps nested play-fab from navigating) */
    $$('[data-href]').forEach(function (el) {
      el.addEventListener('click', function (e) {
        if (e.target.closest('.play-fab') || e.target.closest('button') || e.target.closest('a')) return;
        window.location.href = el.dataset.href;
      });
    });
  }

  /* --------------------------- Detail pages --------------------------- */
  function initDetail() {
    if (!document.querySelector('[data-detail]')) return;
    var params = new URLSearchParams(window.location.search);
    if (params.toString()) {
      var art = params.get('art');
      $$('[data-p]').forEach(function (el) {
        var key = el.dataset.p;
        if (params.has(key)) el.textContent = params.get(key);
      });
      $$('[data-p-art]').forEach(function (el) {
        if (art && /^art\d+$/.test(art)) {
          for (var i = 1; i <= 10; i++) el.classList.remove('art' + i);
          el.classList.add(art);
        }
        var glyph = params.get('glyph');
        if (glyph) el.setAttribute('data-glyph', glyph);
      });
      var artist = params.get('artist');
      if (artist) {
        $$('[data-artist-link]').forEach(function (a) {
          var q = 'artist.html?name=' + encodeURIComponent(artist);
          if (art && /^art\d+$/.test(art)) q += '&art=' + art;
          if (artist) q += '&glyph=' + encodeURIComponent(artist.charAt(0));
          a.href = q;
        });
      }
      var name = params.get('name');
      if (name && document.querySelector('.det-hero.artist')) {
        $$('[data-artist-link]').forEach(function (a) {
          a.href = 'artist.html?name=' + encodeURIComponent(name);
        });
      }
      var titleEl = document.querySelector('.det-title');
      if (titleEl) document.title = 'sonvel — ' + titleEl.textContent;
    }
    /* in-page list filter */
    $$('input[data-filter]').forEach(function (input) {
      var scope = input.closest('[data-filter-scope]') || document;
      var rows = $$('.trow', scope);
      input.addEventListener('input', function () {
        var q = input.value.trim().toLowerCase();
        rows.forEach(function (row) {
          row.style.display = !q || row.textContent.toLowerCase().indexOf(q) !== -1 ? '' : 'none';
        });
      });
    });
  }

  /* --------------------------- Spec TOC spy --------------------------- */
  function initSpec() {
    var links = $$('.spec-toc a');
    if (!links.length) return;
    var sections = links.map(function (a) { return document.querySelector(a.getAttribute('href')); }).filter(Boolean);
    links.forEach(function (a) {
      a.addEventListener('click', function (e) {
        var el = document.querySelector(a.getAttribute('href'));
        if (el) {
          e.preventDefault();
          el.scrollIntoView({ behavior: 'smooth', block: 'start' });
        }
      });
    });
    if ('IntersectionObserver' in window) {
      var io = new IntersectionObserver(function (entries) {
        entries.forEach(function (entry) {
          if (entry.isIntersecting) {
            links.forEach(function (a) {
              a.classList.toggle('active', a.getAttribute('href') === '#' + entry.target.id);
            });
          }
        });
      }, { root: $('.main'), rootMargin: '-10% 0px -75% 0px', threshold: 0 });
      sections.forEach(function (s) { io.observe(s); });
    }
  }

  function boot() {
    initGlobal();
    initNowPlaying();
    initSettings();
    initLibrary();
    initPlaylist();
    initDetail();
    initSpec();
    syncTransport();
    syncLyrics();
    window.setInterval(function () {
      if (!state.playing) return;
      state.time += 1;
      if (state.time >= state.duration) state.time = 0;
      syncTransport();
      syncLyrics();
    }, 1000);
  }

  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', boot);
  } else {
    boot();
  }
})();
