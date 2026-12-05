/* Мост страницы с Rust. Страница ждёт объект GCNative (см. <script id="gc-native-http"> в index.html).
   Шаг 1: http и open. Шаги 2–3: perm, ask, note, token. */
(function () {
  if (window.GCNative) return;
  function inv(cmd, args) { return window.__TAURI__.core.invoke(cmd, args); }

  window.GCNative = {
    app: 'tauri-rust',
    /* Запрос к gramcord.online выполняет Rust (свой DNS через DoH, rustls). Ответ возвращается в gcNativeHttp(id, status, text). */
    http: function (id, url, method, body) {
      inv('gc_http', { url: String(url), method: String(method || 'GET'), body: body == null ? '' : String(body) })
        .then(function (r) { window.gcNativeHttp(id, r.status, r.text); },
              function (e) { window.gcNativeHttp(id, 0, String((e && e.message) || e)); });
    },
    /* Открыть ссылку во внешнем приложении (браузер, Telegram). */
    open: function (u) { inv('gc_open', { url: String(u) }).catch(function () {}); }
  };

  /* Ссылки target=_blank и window.open открываем снаружи, иначе в окне приложения они не работают.
     document.open() в загрузчике стирает обработчики, поэтому их вешает функция __gcBind, её вызывает загрузчик после замены страницы. */
  function onClick(e) {
    var a = e.target && e.target.closest && e.target.closest('a[href]');
    if (!a) return;
    var h = a.href || '';
    if (/^(https?:|tg:|mailto:)/i.test(h) && (a.target === '_blank' || h.indexOf(location.origin) !== 0)) {
      e.preventDefault();
      window.GCNative.open(h);
    }
  }
  window.__gcBind = function () {
    window.removeEventListener('click', onClick, true);
    window.addEventListener('click', onClick, true);
  };
  window.__gcBind();

  /* Плашка «Доступно обновление»: страница уже скачана, применится после перезапуска страницы. */
  window.__gcOta = function () {
    if (document.getElementById('gc-ota')) return;
    var b = document.createElement('div');
    b.id = 'gc-ota';
    b.textContent = 'Доступно обновление. Нажмите, чтобы применить';
    b.style.cssText = 'position:fixed;left:12px;right:12px;bottom:calc(76px + env(safe-area-inset-bottom,0px));z-index:2147483647;background:#3390ec;color:#fff;padding:12px 14px;border-radius:12px;font:600 14px system-ui,sans-serif;text-align:center;box-shadow:0 4px 18px rgba(0,0,0,.35)';
    b.onclick = function () { location.reload(); };
    (document.body || document.documentElement).appendChild(b);
  };
  var wo = window.open;
  window.open = function (u) {
    if (u) { window.GCNative.open(String(u)); return null; }
    return wo ? wo.apply(window, arguments) : null;
  };
})();
