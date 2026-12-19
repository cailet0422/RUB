// node tests/tools/dom.cjs > /tmp/rub-tools.html
// Open the generated file in RUB. No server or third-party script is needed.
const { readFileSync } = require("node:fs");
const path = require("node:path");
const source = name => readFileSync(path.join(__dirname, "../../src/", name + ".js"), "utf8");

function exercise(find, page, snapshot, idle, inspect) {
  const output = document.getElementById("output");
  const test = document.getElementById("test");
  const passed = [];
  const failures = [];
  const check = (label, fn) => {
    try {
      if (!fn()) throw Error("assertion failed");
      passed.push(label);
    } catch (e) {
      failures.push(label + " — " + e);
    }
  };
  const stats = (query, cs, step) => find(query, cs, step).join("/");
  const original = test.innerHTML;
  const first = test.firstChild;
  check("match case", () => stats("Alpha", true, 0) === "1/1");
  check("all visible matches", () => stats("alpha", false, 0) === "1/2" && test.querySelectorAll("mark").length === 2);
  const initialMark = test.querySelector("mark");
  check("next keeps live highlights", () => stats("alpha", false, 1) === "2/2" && test.querySelector("mark") === initialMark);
  check("wrap forward", () => stats("alpha", false, 1) === "1/2");
  check("wrap backward", () => stats("alpha", false, -1) === "2/2");
  check("literal metacharacters", () => stats(".*[X]", false, 0) === "1/1");
  check("Korean inline text", () => stats("안녕하세요", false, 0) === "1/1" && test.querySelectorAll("mark").length === 2);
  check("clear restores text identity", () => stats("", false, 0) === "0/0" && test.innerHTML === original && test.firstChild === first);
  check("edits survive cleanup", () => {
    find("Alpha", true, 0);
    test.querySelector("mark").textContent = "Beta";
    window.__rubFind.clear();
    return test.textContent.startsWith("Beta") && !test.querySelector("mark");
  });
  check("large result counts", () => {
    const many = document.createElement("div");
    many.textContent = "가".repeat(1002);
    document.body.appendChild(many);
    const ok = stats("가", true, 0) === "1/1002" && many.querySelectorAll("mark").length === 1000 &&
      stats("가", true, -1) === "1002/1002";
    stats("", true, 0);
    many.remove();
    return ok;
  });
  check("quiet form", () => idle());
  const field = document.getElementById("field");
  field.value = "unsaved";
  check("dirty form", () => !idle());
  field.value = "";
  const selection = document.getElementById("selection");
  selection.selectedIndex = 1;
  check("changed selection", () => !idle());
  selection.selectedIndex = 0;
  const editor = document.getElementById("editor");
  editor.setAttribute("contenteditable", "true");
  check("editor", () => !idle());
  editor.removeAttribute("contenteditable");
  const password = document.getElementById("password");
  password.setAttribute("value", "private-text");
  check("password", () => !idle());
  check("inspector masks form secrets", () => {
    const snapshot = inspect();
    const field = snapshot.nodes.find(n => n.attributes.some(([k, v]) => k === "id" && v === "password"));
    return field && !JSON.stringify(snapshot).includes("private-text") && !snapshot.limited;
  });
  check("inspector reads geometry and styles", () => {
    const node = inspect().nodes.find(n => n.tag === "h1");
    return node.box[2] > 0 && node.box[3] > 0 && node.styles.display === "block";
  });
  check("serialized source", () => page(false).includes("<script>") && page(false).includes("안녕"));
  check("oversized source", () => page(false, 1) === null && page(true, 1) === null);
  check("static HTML excludes scripts and passwords", () => {
    const saved = page(true);
    return !saved.includes("private-text") && !saved.includes("<script>") && saved.includes("Content-Security-Policy") &&
      saved.includes("안녕") && saved.includes("UTF-8") && password.value === "private-text";
  });
  password.value = "";
  check("measure and scroll", () => {
    scrollTo(0, 45);
    const [w, h, vw, vh] = snapshot(8);
    return w >= vw && h > vh && window.__rubSnapshot.move(0, vh) && Math.abs(scrollY - vh) <= 1;
  });
  check("restore scroll and fixed controls", () => {
    window.__rubSnapshot.restore();
    return !window.__rubSnapshot && Math.abs(scrollY - 45) <= 1 &&
      document.getElementById("fixed").style.visibility === "visible";
  });
  scrollTo(0, 0);
  output.textContent = (failures.length ? "Failed\n" + failures.join("\n") + "\n\n" : "") + "Passed\n" + passed.join("\n");
  output.style.color = failures.length ? "#982300" : "#00663e";
  document.title = "RUB tools " + (failures.length ? failures.length + " failed" : passed.length + " passed");
  document.getElementById("heading").textContent = document.title;
}

process.stdout.write(`<!DOCTYPE html>
<meta charset="utf-8"><title>RUB tools running</title>
<style>body{margin:36px;min-height:250vh;font:18px sans-serif}pre{font:18px/1.4 monospace}</style>
<h1 id="heading">RUB tools running</h1><pre id="output"></pre>
<p id="test">Alpha alpha <b>안녕</b>하세요 .*[x] <span hidden>alpha</span><span style="display:none">alpha</span></p>
<input id="field"><select id="selection"><option>A<option>B</select><input type="password" id="password"><p id="editor"></p>
<div id="fixed" style="position:fixed;right:40px;top:40px;visibility:visible">RUB</div>
<script>
addEventListener("load", () => {
  const find = ${source("engine/find")};
  const page = ${source("engine/page")};
  const snapshot = ${source("engine/snapshot")};
  const idle = () => ${source("tab_sleep_probe")};
  const inspect = () => ${source("engine/inspect")};
  (${exercise})(find, page, snapshot, idle, inspect);
});
</script>`);
