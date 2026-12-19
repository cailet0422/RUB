(() => {
  const $ = id => document.getElementById(id);
  const labels = {
    ko: ["요소 검사", "태그, 속성 또는 텍스트 검색", "새로고침", "읽기 전용", "일부 요소만 표시", "표시할 요소가 없습니다. 웹페이지에서 F12를 눌러 다시 여세요.", "위치와 크기", "속성", "계산된 스타일"],
    en: ["Inspect elements", "Find tags, attributes or text", "Refresh", "Read only", "Partial list", "No elements available. Press F12 on a web page to reopen.", "Position and size", "Attributes", "Computed styles"],
    ja: ["要素を検査", "タグ、属性、テキストを検索", "更新", "読み取り専用", "一部のみ表示", "要素がありません。ウェブページで F12 を押して開き直してください。", "位置とサイズ", "属性", "計算済みスタイル"],
  };
  let words, rows = [], limited = false, selected, request = 0;
  const text = v => typeof v === "string" ? v.slice(0, 256) : "";
  const el = (tag, value) => {
    const node = document.createElement(tag);
    node.textContent = value;
    return node;
  };

  // Every field originates in an untrusted document. Render only text and
  // bounded numeric offsets, never attributes, HTML, URLs or style strings.
  function normalize(item) {
    const attrs = Array.isArray(item.attributes) ? item.attributes.slice(0, 12)
      .filter(Array.isArray).map(a => [text(a[0]), text(a[1])]) : [];
    const styles = Object.entries(item.styles || {}).slice(0, 16).map(([k, v]) => [text(k), text(v)])
      .sort(([a], [b]) => a < b ? -1 : a > b ? 1 : 0);
    const tag = text(item.tag), content = text(item.text);
    const box = Array.isArray(item.box) ? item.box.slice(0, 4).map(n => Number.isFinite(n) ? n : 0) : [];
    const depth = Number.isInteger(item.depth) ? Math.max(0, Math.min(item.depth, 60)) : 0;
    const summary = attrs.map(([k, v]) => ' ' + k + '="' + v + '"').join("") + ">" + content;
    return { tag, attrs, styles, box, depth, summary, query: (tag + summary).toLowerCase() };
  }

  function select(row, button) {
    if (selected) selected.setAttribute("aria-pressed", "false");
    selected = button;
    button.setAttribute("aria-pressed", "true");
    const details = $("details");
    details.textContent = "";
    const [x, y, width, height] = row.box;
    details.append(el("h2", words[6]), el("div", "x " + x + " · y " + y + " · " + width + " × " + height + " px"));
    for (const [label, list] of [[words[7], row.attrs], [words[8], row.styles]]) {
      const dl = el("dl", "");
      if (!list.length) dl.textContent = "—";
      for (const [key, value] of list) dl.append(el("dt", key), el("dd", value));
      details.append(el("h2", label), dl);
    }
  }

  function render() {
    const tree = $("tree"), query = $("query").value.toLowerCase().trim();
    tree.textContent = $("details").textContent = "";
    selected = null;
    let count = 0;
    const fragment = document.createDocumentFragment();
    for (const row of rows) {
      if (query && !row.query.includes(query)) continue;
      const button = el("button", "");
      button.style.paddingLeft = (8 + (query ? 0 : Math.min(24, row.depth) * 12)) + "px";
      button.append(el("b", "<" + row.tag), document.createTextNode(row.summary));
      button.onclick = () => select(row, button);
      fragment.append(button);
      if (!count++) select(row, button);
    }
    tree.append(fragment);
    tree.scrollTop = 0;
    $("status").textContent = !rows.length ? words[5]
      : words[3] + " · " + count + " / " + rows.length + (limited ? " · " + words[4] : "");
  }

  async function refresh() {
    const ticket = ++request;
    $("refresh").disabled = true;
    try {
      const raw = await BRRR.call("inspect_read");
      if (ticket !== request) return;
      const data = typeof raw === "string" ? JSON.parse(raw) : null;
      $("site").textContent = text(data?.title);
      rows = Array.isArray(data?.nodes) ? data.nodes.slice(0, 800).filter(v => v && typeof v === "object").map(normalize) : [];
      limited = !!data?.limited;
    } catch {
      rows = [];
      $("site").textContent = "";
    } finally {
      if (ticket === request) {
        $("refresh").disabled = false;
        render();
      }
    }
  }

  function settings(value) {
    BRRR.applySettings(value);
    words = labels[BRRR.lang] || labels.ko;
    document.title = $("title").textContent = words[0];
    $("query").placeholder = words[1];
    $("refresh").textContent = words[2];
    render();
  }
  BRRR.on("settings", settings);
  BRRR.call("get_state").then(state => {
    settings(state.settings);
    $("query").oninput = render;
    $("refresh").onclick = refresh;
    function clear() {
      ++request;
      rows = [];
      $("site").textContent = "";
      $("query").value = "";
      $("refresh").disabled = false;
      render();
    }
    BRRR.on("inspect_expired", clear);
    document.addEventListener("visibilitychange", () => document.hidden ? clear() : refresh());
    refresh();
  });
})();
