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

  /* Ссылки target=_blank и window.open открываем снаружи, иначе в окне приложения они не работают. */
  document.addEventListener('click', function (e) {
    var a = e.target && e.target.closest && e.target.closest('a[href]');
    if (!a) return;
    var h = a.href || '';
    if (/^(https?:|tg:|mailto:)/i.test(h) && (a.target === '_blank' || h.indexOf(location.origin) !== 0)) {
      e.preventDefault();
      window.GCNative.open(h);
    }
  }, true);
  var wo = window.open;
  window.open = function (u) {
    if (u) { window.GCNative.open(String(u)); return null; }
    return wo ? wo.apply(window, arguments) : null;
  };
})();
