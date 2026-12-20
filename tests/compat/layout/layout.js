"use strict";
const byId = id => document.getElementById(id);
const probe = byId("probe");
const cases = [];
const wait = ms => new Promise(resolve => setTimeout(resolve, ms));
const rect = el => el.getBoundingClientRect();
const w = el => rect(el).width;
const h = el => rect(el).height;
const x = el => rect(el).left - rect(el.parentElement).left;
const y = el => rect(el).top - rect(el.parentElement).top;
const metrics = el => [x(el), y(el), w(el), h(el)];

function sample(id, expected, read, tolerance = 0.1) {
  let actual, ok = false;
  try {
    actual = read();
    const same = (a, b) => Array.isArray(b)
      ? Array.isArray(a) && a.length === b.length && b.every((item, i) => same(a[i], item))
      : typeof b === "number" ? Number.isFinite(a) && Math.abs(a - b) <= tolerance : a === b;
    ok = same(actual, expected);
  } catch (err) {
    actual = String(err);
  }
  cases.push({id, expected, actual, ok});
}

function box(style, content = "", name = "") {
  const el = document.createElement("div");
  el.className = name;
  el.style.cssText = style;
  el.innerHTML = content;
  probe.replaceChildren(el);
  return el;
}

function subgrids() {
  const parent = "display:grid;width:224px;grid-template-columns:40px 1fr 60px;gap:12px;";
  const child = "display:grid;grid-template-columns:subgrid;grid-column:1/-1;";
  const contents = "<i></i><i></i><i></i>";
  const grid = (style = "", items = contents, rootStyle = "") =>
    box(parent + rootStyle, '<div style="' + child + style + '">' + items + '</div>').firstChild;
  const columns = el => Array.from(el.children, item => [x(item),w(item)]);
  sample("grid.subgrid-span", [[0,100],[112,60]], () =>
    columns(grid("grid-column:2/-1", "<i></i><i></i>")));
  sample("grid.subgrid-reversed-range", [[0,100],[112,60]], () =>
    columns(grid("grid-column:-1/2", "<i></i><i></i>")));
  sample("grid.subgrid-rows", [52,28,100,38], () => {
    const el = grid("grid-row:1/-1;grid-template-rows:subgrid", '<b style="grid-area:2/2"></b>',
      "grid-template-rows:22px 38px;row-gap:6px");
    return metrics(el.firstChild);
  });
  sample("grid.subgrid-nested", [[0,40],[52,100],[164,60]], () =>
    columns(grid("", '<div style="' + child + '">' + contents + '</div>').firstChild));
  sample("grid.subgrid-empty", ["subgrid [] [] [] []",224], () => {
    const el = grid("", "");
    return [getComputedStyle(el).gridTemplateColumns,w(el)];
  });
  sample("grid.subgrid-mutate", [40,70,40], () => {
    const el = grid();
    return [40,70,40].map(first => {
      el.parentElement.style.gridTemplateColumns = first + "px 1fr 60px";
      return w(el.firstChild);
    });
  });
  sample("grid.subgrid-resize", [100,160,100], () => {
    const el = grid();
    return [224,284,224].map(width => {
      el.parentElement.style.width = width + "px";
      return w(el.children[1]);
    });
  });
  sample("grid.subgrid-rtl", [[184,40],[72,100],[0,60]], () =>
    columns(grid("", contents, "direction:rtl")));
  sample("grid.subgrid-opposite", [[164,60],[52,100],[0,40]], () =>
    columns(grid("direction:rtl")));
  sample("grid.subgrid-padding", [[4,36],[52,100],[164,56]], () =>
    columns(grid("padding:0 4px")));
  sample("grid.subgrid-gap", [[0,46],[46,112],[158,66]], () =>
    columns(grid("column-gap:0")));
  sample("grid.subgrid-parent-names", [[52,100]], () => columns(
    grid("", '<i style="grid-column:middle/last"></i>', "grid-template-columns:40px [middle] 1fr [last] 60px")));
  sample("grid.subgrid-local-names", ["subgrid [] [middle] [last] []",[[52,100]]], () => {
    const el = grid("grid-template-columns:subgrid [] [middle] [last]",
      '<i style="grid-column:middle/last"></i>');
    return [getComputedStyle(el).gridTemplateColumns,columns(el)];
  });
  sample("grid.subgrid-zero-track", [[0,0],[12,140],[164,60]], () =>
    columns(grid("", contents, "grid-template-columns:0 1fr 60px")));
  sample("grid.subgrid-implicit", [80,0], () => {
    const el = box("display:grid;width:80px", '<div style="' + child + '"><i></i></div>');
    return [w(el.firstChild.firstChild), x(el.firstChild.firstChild)];
  });
}

function motionPaths() {
  const path = "path('M10 20H110')";
  const target = (style, parentStyle = "") => {
    const container = box("position:relative;width:300px;height:160px;" + parentStyle, "<div></div>");
    Object.assign(container.firstChild.style, {
      position:"absolute", left:"30px", top:"40px", width:"20px", height:"10px",
      offsetAnchor:"0 0", transformOrigin:"0 0",
    });
    container.firstChild.style.cssText += ";" + style;
    return container.firstChild;
  };
  const measure = (value, distance, style = "", parent = "") =>
    metrics(target("offset-path:" + value + ";offset-distance:" + distance + ";" + style, parent));
  sample("motion.path", [90,60,20,10], () => measure(path, "50%"));
  for (const [id, at, expected] of [
    ["curve","50%",[60,20,20,10]], ["line","50%",[80,85,10,20]],
    ["rect","50%",[120,75,10,20]], ["circle","0%",[120,80,10,20]],
    ["missing","20%",[0,0,20,10]],
  ]) {
    sample("motion.svg-" + id, expected, () => measure("url(#motion-" + id + ")", at));
  }
  sample("motion.svg-live", [60,100,60], () => {
    const el = target("offset-path:url(#motion-curve);offset-distance:50%");
    return [100,180,100].map(width => {
      byId("motion-curve").setAttribute("d", "M10 20h" + width);
      return x(el);
    });
  });
  for (const zoom of [1.5, 2]) {
    const scaled = a => a.map(v => v * zoom);
    for (const [kind, data, expected] of [
      ["line", path, [90,60,20,10]],
      ["relative", "path('M0 0q50 100 100 0')", [80,90,20,10]],
      ["arc", "path('M0 50A50 50 0 0 1 100 50')", [80,40,20,10]],
    ]) {
      sample("motion.zoom-" + zoom + "-" + kind, scaled(expected),
        () => measure(data, "50%", "zoom:" + zoom));
    }
  }
  sample("motion.path-clamp", [[40,60,20,10],[140,60,20,10]], () =>
    ["-5%","200%"].map(d => measure(path, d)));
  sample("motion.path-moveto", [130,58,10,20], () =>
    measure("path('M0 0h2M110 15v8')","50%"));
  sample("motion.path-loop", [[30,30,10,20],[40,40,20,10]], () =>
    ["-12.5%","112.5%"].map(d => measure("path('M0 0H20V20H0Z')",d)));
  sample("motion.path-reverse", [70,50,20,10], () => measure(path,"50%","offset-rotate:reverse"));
  sample("motion.path-center", [80,55,20,10], () =>
    measure(path, "50%","offset-anchor:auto;transform-origin:center"));
  sample("motion.anchor", [70,55,20,10], () =>
    measure(path,"50%","offset-anchor:right center;transform-origin:4px 3px"));
  sample("motion.path-cubic", [80,115,20,10], () =>
    measure("path('M0 0 C0 100 100 100 100 0')","50%"));
  sample("motion.path-quadratic", [80,90,20,10], () =>
    measure("path('M0 0 Q50 100 100 0')","50%"));
  sample("motion.path-arc", [80,40,20,10], () =>
    measure("path('M0 50 A50 50 0 0 1 100 50')","50%"));
  sample("motion.shape", [65,20,20,10], () =>
    measure("shape(from 15px 20px,hline by 100px)","50%"));
  sample("motion.shape-percent", [75,80,20,10], () =>
    measure("shape(from 0 50%,hline to 50%)","50%"));
  sample("motion.ray", [190,80,20,10], () => measure("ray(90deg)","50%"));
  sample("motion.ray-auto", [60,40,20,10], () =>
    measure("ray(90deg)","100%","offset-position:auto"));
  sample("motion.ray-contain", [290,80,20,10], () =>
    measure("ray(90deg sides contain)","100%"));
  sample("motion.ray-at", [80,20,20,10], () =>
    measure("ray(90deg sides at 20px 20px)","60px"));
  sample("motion.ray-negative", [120,80,20,10], () => measure("ray(90deg)","-30px"));
  sample("motion.circle", [110,60,10,20], () => measure("circle(40px)","50%"));
  sample("motion.ellipse", [130,110,20,10], () => measure("ellipse(60px 40px)","25%"));
  sample("motion.inset", [22,10,20,10], () => measure("inset(10px 12px)","10px"));
  sample("motion.round-rect", [30,10,20,10], () => measure("inset(10px round 20px)","0%"));
  sample("motion.polygon", [90,50,10,20], () =>
    measure("polygon(0% 0%,100px 0,100px 100px,0 100px)","37.5%"));
  for (const [name,expected] of [["border-box",310],["padding-box",306],["content-box",300]]) {
    sample("motion." + name, [expected,expected - 130,10,20], () =>
      measure(name,"50%","","border:4px solid;padding:6px"));
  }
  for (const [shape, expected] of [
    ["bevel",[70,20,10,10]], ["square",[45,-5,10,10]],
    ["scoop",[95 - 50*Math.SQRT1_2,-5 + 50*Math.SQRT1_2,10,10]],
    ["round",[45 + 50*Math.SQRT1_2,45 - 50*Math.SQRT1_2,10,10]],
    ["notch",[45,45,10,10]],
  ]) {
    sample("motion.corner-" + shape, expected, () => measure("border-box","12.5%",
      "width:10px;offset-rotate:0deg;offset-anchor:center",
      "width:100px;height:100px;border-radius:50px;corner-shape:" + shape));
  }
  sample("motion.transform-order", [63,204,10,40], () =>
    measure("path('M0 0H100')","50%","translate:43px 24px;rotate:90deg;scale:2 1;transform:translateX(20px)"));
  sample("motion.dynamic-distance", [40,130,40], () => {
    const el = target("offset-path:" + path);
    return ["0%","90%","0%"].map(value => { el.style.offsetDistance = value; return x(el); });
  });
  sample("motion.remove-path", [40,30,40], () => {
    const el = target("");
    return [path,"none",path].map(value => { el.style.offsetPath = value; return x(el); });
  });
  sample("motion.overflow", [370,300], () => {
    const el = target("offset-path:path('M0 0H320');offset-distance:100%","overflow:auto");
    const a = el.parentElement.scrollWidth;
    el.style.offsetPath = "none";
    return [a,el.parentElement.scrollWidth];
  });
  for (const [property, original, changed] of [
    ["width","340px","20px"],
    ["transform","translateX(320px)","none"],
    ["translate","320px","none"],
  ]) {
    sample("overflow.absolute-" + property, [370,300,370,300], () => {
      const el = target("", "overflow:auto");
      return [original,changed,original,changed].map(value => {
        el.style[property] = value;
        return el.parentElement.scrollWidth;
      });
    });
  }
  sample("motion.hit-testing", [true,false], () => {
    const el = target("visibility:visible;background:green;z-index:100;offset-path:" + path + ";offset-distance:50%");
    return [[99,65],[35,45]].map(([x,y]) => document.elementFromPoint(x,y) === el);
  });
  sample("motion.animation", [65,115], () => {
    const el = target("offset-path:" + path);
    const animation = el.animate([{offsetDistance:"0%"},{offsetDistance:"100%"}], {duration:100,fill:"both"});
    animation.pause();
    const positions = [25,75].map(t => { animation.currentTime = t; return x(el); });
    animation.cancel();
    return positions;
  });
  probe.replaceChildren();
}

async function fontSizeAdjust() {
  // metrics.ttf uses x-height 0.5, cap height 0.7, zero advance 0.4
  // and water advance 0.8. It is independent of installed desktop fonts.
  const face = new FontFace("RUBMetrics", 'url("/metrics.ttf")');
  document.fonts.add(face);
  const loaded = await Promise.race([
    face.load().then(() => true, () => false), wait(4000).then(() => false),
  ]);
  sample("font.loaded", true, () => loaded);
  if (!loaded) return;
  const element = box("font:100px/1 RUBMetrics;display:inline-block", "A");
  function set(value) { element.style.fontSizeAdjust = value; return getComputedStyle(element); }
  for (const [value, expected, label = value] of [
    ["none",60], ["0.25",30], ["ex-height 1",120], ["cap-height 0.35",30],
    ["ch-width 0.8",120], ["ic-width 0.4",30], ["ic-height 2",120],
    ["from-font",60], ["cap-height from-font",60], ["ch-width from-font",60],
    ["0",0], ["none",60,"reset"],
  ]) {
    sample("font.adjust-" + label, [100,100,expected], () => {
      const style = set(value);
      return [parseFloat(style.fontSize), h(element), w(element)];
    }, 0.3);
  }
  for (const [unit, expected] of [["em",100],["ex",25],["cap",35],["ch",20],["ic",40]]) {
    sample("font.unit-" + unit, expected, () => {
      set("0.25");
      element.style.width = "1" + unit;
      return w(element);
    }, 0.3);
  }
  sample("font.adjust-inherit", [30,60,30], () => {
    element.style.width = "auto";
    element.innerHTML = "<span>A</span>";
    return ["inherit","none","inherit"].map(value => {
      element.firstChild.style.fontSizeAdjust = value;
      return w(element.firstChild);
    });
  },0.3);
  // Three CSS faces share bytes with each other and with the JS face above.
  // A cache keyed only by URL and font-size will mix their metrics.
  const families = ["RUBBase","RUBLarge","RUBOver"];
  const loadCSS = Promise.all(families.map(f => document.fonts.load("100px " + f, "A")));
  const cssLoaded = await Promise.race([
    loadCSS.then(a => a.every(v => v.length === 1), () => false), wait(4000).then(() => false),
  ]);
  sample("font.css-faces", true, () => cssLoaded);
  for (const [id, family, factor, width, height] of [
    ["base","RUBBase","none",60,100], ["large","RUBLarge","none",90,150],
    ["override","RUBOver","none",60,170], ["base-again","RUBBase","none",60,100],
    ["resized","RUBOver","1",120,340], ["precedence","RUBLarge","0.5",60,100],
  ]) {
    sample("font.css-" + id, [width,height], () => {
      element.style.cssText = "display:inline-block;font:100px " + family;
      element.textContent = "A";
      set(factor);
      return [w(element),h(element)];
    },0.3);
  }
  probe.replaceChildren();
}

function clipPaths(stage, changed) {
  const samples = [[8,22],[56,22],[24,28],[28,55]];
  byId("clip-rect").setAttribute("x",changed ? "0.5" : "0");
  const boxes = [
    ["polygon",changed ? "polygon(0 0,100% 0,100% 100%)" : "polygon(0 0,100% 0,0 100%)",
      changed ? "0100" : "1010"],
    ["winding","path(" + (changed ? "nonzero" : "evenodd") +
      ",'M0 0H64V64H0Z M16 16H48V48H16Z')",changed ? "1111" : "1101"],
    ["shape","shape(from 0 0,curve to 64px 64px with 64px 0,hline to 0,close)", "1011"],
    ["subpaths",changed ? "path('M0 0H8V32H0 M24 0H32V32H24')" :
      "path('M0 0H16V64H0 M48 0H64V64H48')","1100"],
    ["nested",changed ? "none" : "polygon(0 0,100% 0,100% 50%,0 50%)",
      changed ? "1011" : "1010"],
    ["empty",changed ? "polygon(0 0,100% 0,100% 100%,0 100%)" : "polygon(0 0,0 0,0 0)",
      changed ? "1111" : "0000"],
    ["svg-relative","url(#clip-relative)",changed ? "0100" : "1011"],
    ["svg-local","url(#clip-local)","1101"],
  ];
  boxes.forEach(([id, path, expected], index) => {
    const left = 24 + index * 76 + (index >= 6 ? 96 : 0);
    let el = byId("clip-" + id);
    if (!el) {
      const wrapper = document.createElement("div");
      wrapper.style.cssText = "left:" + left + "px;top:392px;width:64px;height:64px";
      if (id === "nested") wrapper.style.clipPath = "inset(0 50% 0 0)";
      el = document.createElement("div");
      el.id = "clip-" + id;
      el.style.cssText = "width:100%;height:100%";
      el.innerHTML = '<div style="height:100%;background:#18b875"></div>';
      wrapper.appendChild(el);
      byId("board").appendChild(wrapper);
    }
    if (id === "subpaths") {
      el.style.zoom = changed ? "2" : "1";
      el.style.width = el.style.height = changed ? "32px" : "64px";
    }
    el.style.clipPath = path;
    sample("clip.hit-" + stage + "-" + id, expected, () => samples.map(([u,v]) =>
      el.contains(document.elementFromPoint(left + u,392 + v)) ? "1" : "0").join(""));
  });
}

function gapRules(stage, changed) {
  const grid = "display:grid;grid:20px 20px / 20px 20px;";
  const flex = "display:flex;flex-wrap:wrap;";
  const style = [
    grid,
    grid + "rule-break:intersection;rule-inset:8px;",
    flex,
    flex + "flex-direction:column;",
    grid + "direction:rtl;row-rule-inset-start:12px;",
    grid + "column-rule-visibility-items:between;",
  ];
  for (const [i, mode] of style.entries()) {
    let box = byId("gaps" + i);
    if (!box) {
      box = document.createElement("div");
      box.id = "gaps" + i;
      box.style.cssText = "top:470px;left:" + (24 + i*76) + "px;width:52px;height:52px;gap:12px;" +
        "column-rule:6px solid #1569d4;row-rule:6px solid #c42255;" + mode;
      box.innerHTML = '<b style="width:20px;height:20px"></b>'.repeat(i === 5 ? 3 : 4);
      byId("board").appendChild(box);
    }
    box.style.ruleOverlap = changed ? "column-over-row" : "row-over-column";
    if (i === 0) {
      // Rules must end at the outer tracks, including after alignment.
      box.style.width = "68px";
      box.style.height = "60px";
      box.style.placeContent = changed ? "end" : "start";
    } else if (i === 1) {
      // With both sides spanning, no horizontal gutter meets the column.
      for (const [j, cell] of Array.from(box.children).entries()) {
        cell.style.display = changed && j >= 2 ? "none" : "";
        cell.style.gridRow = changed ? "span 2" : "auto";
      }
    } else if (i === 4) {
      box.lastChild.style.display = "none";
      box.children[2].style.gridColumn = "1 / -1";
      box.style.columnRuleBreak = changed ? "none" : "normal";
    } else if (i === 5) {
      box.style.columnRuleVisibilityItems = changed ? "around" : "between";
    }
    if (!i) {
      sample("gap.layout-" + stage, changed ? [[16,8,20,20],[48,40,20,20]] : [[0,0,20,20],[32,32,20,20]], () =>
        [metrics(box.firstChild),metrics(box.lastChild)]);
    }
  }
}

function gapJunctions(changed) {
  const base = "top:268px;width:64px;height:64px;display:grid;grid:repeat(3,16px)/repeat(3,16px);" +
    "gap:8px;column-rule:6px solid #1569d4;row-rule:6px solid #c42255;";
  let isolated = byId("capTest");
  if (!isolated) {
    isolated = document.createElement("div");
    isolated.id = "capTest";
    isolated.style.cssText = base + "left:770px;rule-visibility-items:between;rule-inset:overlap-join";
    isolated.innerHTML = "<b></b><b></b><b></b>" +
      '<b style="grid-row:3"></b><b style="grid-row:3"></b><b style="grid-row:3"></b>';
    byId("board").appendChild(isolated);
  }
  // Isolated endpoints at an empty track remain caps. Only the
  // interior endpoints have an 8px basis for a percentage inset.
  isolated.style.ruleInsetCap = changed ? "50%" : "overlap-join";
  let crossed = byId("joinTest");
  if (!crossed) {
    crossed = document.createElement("div");
    crossed.id = "joinTest";
    crossed.style.cssText = base + "left:856px;rule-overlap:column-over-row;" +
      "column-rule-break:intersection;column-rule-inset-junction:6px overlap-join";
    crossed.innerHTML = "<b></b>".repeat(9);
    byId("board").appendChild(crossed);
  }
  crossed.style.rowRuleWidth = changed ? "10px, 2px" : "2px, 10px";
}

function gapLists(stage, changed) {
  const blue = "4px solid #1569d4", green = "4px solid #18b875";
  const red = "4px solid #c42255", orange = "4px solid #fc8626";
  const auto = blue + ", repeat(auto, " + green + ", " + red + "), " + orange;
  const cycle = "repeat(2, " + red + ", " + blue + ")";
  for (let i = 0; i < 3; i++) {
    let el = byId("list" + i);
    if (!el) {
      el = document.createElement("div");
      el.id = "list" + i;
      el.style.cssText = "top:470px;height:32px;left:" + (486 + 84*i) + "px;width:72px;gap:8px;" +
        (i === 1 ? "display:flex;flex-direction:row-reverse;" : "display:grid;grid:32px / repeat(5,8px);");
      el.innerHTML = '<b style="width:8px;height:32px"></b>'.repeat(5);
      byId("board").appendChild(el);
    }
    el.style.columnRule = i === 2 ? "repeat(1000000000, " + green + ", " + orange + ")" :
      changed ? cycle : auto;
  }
  if (stage === "initial") {
    const el = byId("list0");
    const lists = "3px solid red, repeat(auto, dotted, 5px blue), 6px green";
    const s = document.createElement("i").style;
    s.rule = lists;
    sample("gap.shorthand-roundtrip", lists, () => s.rule);
    sample("gap.shorthand-width", "3px, repeat(auto, medium, 5px), 6px", () => s.rowRuleWidth);
    sample("gap.shorthand-style", "solid, repeat(auto, dotted, none), none", () => s.columnRuleStyle);
    sample("gap.shorthand-color", "red, repeat(auto, currentcolor, blue), green", () => s.rowRuleColor);
    s.columnRuleColor = "red, blue";
    sample("gap.incompatible-groups", ["", ""], () => [s.columnRule, s.rule]);
    sample("gap.calc-count", "repeat(3, 1px)", () => {
      const node = document.createElement("div");
      node.style.ruleWidth = "repeat(calc(8 - 5), 1px)";
      el.append(node);
      const result = getComputedStyle(node).rowRuleWidth;
      node.remove();
      return result;
    });
    for (const [i, bad] of ["repeat(auto, red), repeat(auto, green)", "repeat(0, red)",
                           "repeat(3, repeat(4, 5px))", "green,", "red blue"].entries()) {
      sample("gap.invalid-" + i, false, () => CSS.supports("row-rule", bad));
    }
  }
}

function columnRows() {
  const words = '<div style="block-size:20px"></div>'.repeat(6);
  const fixture = extra => box("width:104px;columns:3 / 20px;column-fill:auto;gap:12px 10px;" + extra, words);
  const rects = el => Array.from(el.children, node => [x(node), y(node)]);
  const rows = [[0,0],[38,0],[76,0],[0,32],[38,32],[76,32]];
  sample("columns.height-wrap", [52, rows], () => {
    const el = fixture("");
    return [h(el), rects(el)];
  });
  sample("columns.explicit-wrap", rows, () => rects(fixture("column-wrap:wrap")));
  sample("columns.nowrap-overflow", [[0,0],[38,0],[76,0],[114,0],[152,0],[190,0]],
    () => rects(fixture("column-wrap:nowrap")));
  sample("columns.wrap-rtl", [[76,0],[38,0],[0,0],[76,32],[38,32],[0,32]],
    () => rects(fixture("direction:rtl")));
  sample("columns.wrap-vertical", [[0,0],[0,38],[0,76],[32,0],[32,38],[32,76]],
    () => rects(fixture("writing-mode:vertical-lr;width:auto;height:104px")));
  sample("columns.reset-wrap", ["auto","28px 3 / 20px",rows], () => {
    const el = fixture("column-wrap:nowrap");
    el.style.columns = "3 28px / 20px";
    const s = getComputedStyle(el);
    return [s.columnWrap,s.columns,rects(el)];
  });
  sample("columns.height-mutation", [[[0,0],[0,20],[38,0],[38,20],[76,0],[76,20]],rows], () => {
    const el = fixture("column-height:40px");
    const first = rects(el);
    el.style.columnHeight = "20px";
    return [first,rects(el)];
  });
  sample("columns.invalid-height", [false,false,false,false], () =>
    ["3 / -1px","2 2 / 1em","/ 2px","2 / 25%"].map(v => CSS.supports("columns", v)));
}

function columnSlices() {
  const fixture = (extra = "", prefix = "", style = "") =>
    box("width:104px;columns:3 / 20px;column-fill:auto;gap:12px 10px;" + extra,
      prefix + '<div style="block-size:85px;' + style + '"></div>');
  const parts = el => {
    const parent = rect(el);
    return Array.from(el.lastChild.getClientRects(), r =>
      [r.left - parent.left, r.top - parent.top, r.width, r.height]);
  };
  const flat = [[0,0,28,20],[38,0,28,20],[76,0,28,20],[0,32,28,20],[38,32,28,5]];
  sample("columns.split-height", flat, () => parts(fixture()));
  sample("columns.split-rtl", flat.map(([x,y,w,h]) => [76-x,y,w,h]), () =>
    parts(fixture("direction:rtl")));
  sample("columns.split-vertical", flat.map(([x,y,w,h]) => [y,x,h,w]), () =>
    parts(fixture("writing-mode:vertical-lr;width:auto;height:104px")));
  sample("columns.split-inline-overflow", [[0,0,28,20],[38,0,28,20],[76,0,28,20],[114,0,28,20],[152,0,28,5]],
    () => parts(fixture("column-wrap:nowrap")));
  sample("columns.split-dynamic", [[[0,0,28,16]],flat], () => {
    const el = fixture();
    el.lastChild.style.blockSize = "16px";
    const first = parts(el);
    el.lastChild.style.blockSize = "85px";
    return [first, parts(el)];
  });
  sample("columns.split-balance", [[0,0,28,30],[38,0,28,30],[76,0,28,30]], () =>
    parts(fixture("columns:3;column-fill:balance", "", "block-size:90px")));
  sample("columns.split-remainder", [[0,12,28,8],[38,0,28,20],[76,0,28,4]], () =>
    parts(fixture("", '<div style="block-size:12px"></div>', "block-size:32px")));
  sample("columns.split-short-auto", [[0,12,28,8],[38,0,28,10]], () =>
    parts(fixture("", '<div style="block-size:12px"></div>', "block-size:18px")));
  sample("columns.split-whole-balance", [[38,10,28,20]], () =>
    parts(fixture("columns:2;column-fill:balance;width:66px", '<div style="height:20px"></div>'.repeat(2),
      "block-size:20px")));
  sample("columns.max-height-one", [[[0,0,28,40]],40], () => {
    const el = fixture("columns:3;max-height:70px", "", "block-size:40px");
    return [parts(el),h(el)];
  });
  sample("columns.max-height-many", [[[0,0,28,35],[38,0,28,35],[76,0,28,15]],35], () => {
    const el = fixture("columns:3;max-height:35px");
    return [parts(el),h(el)];
  });
  sample("columns.split-avoid", [[38,0,28,18]], () =>
    parts(fixture("", '<div style="block-size:12px"></div>', "block-size:18px;break-inside:avoid-column")));
}

function verticalText(name) {
  const axes = ["vertical-rl","vertical-lr","sideways-rl","sideways-lr"];
  for (const [i, mode] of axes.entries()) {
    let text = byId("axis-" + i);
    if (!text) {
      text = document.createElement("div");
      text.id = "axis-" + i;
      text.style.cssText = "left:" + (770 + 64*i) + "px;top:50px;font:40px/40px RUBBase;" +
        "writing-mode:" + mode + ";color:#1569d4;white-space:pre";
      text.textContent = "Ax";
      byId("board").appendChild(text);
    }
    if (name === "initial") {
      for (const display of ["inline-block", "inline", "block"]) {
        const root = box("width:240px", '<span style="display:' + display +
          ';writing-mode:' + mode + ';font:40px/40px RUBBase;white-space:pre">Ax</span>');
        const el = root.firstChild;
        sample("axis." + display + "-" + mode, [mode,40,46,40,120], () => {
          const before = [getComputedStyle(el).writingMode,w(el),h(el)];
          el.style.height = "120px";
          return [...before,w(el),h(el)];
        });
      }
    }
  }
}

function selectionPaint(name) {
  let text = byId("selectionTest");
  if (!text) {
    text = document.createElement("div");
    text.id = "selectionTest";
    text.style.cssText = "left:770px;top:148px;font:40px/40px RUBBase;white-space:pre;" +
      "color:transparent;unicode-bidi:bidi-override";
    text.textContent = "AAA";
    byId("board").appendChild(text);
  }
  const [mode, direction, from, to] = {
    initial:["vertical-rl", "ltr", 0, 1],
    narrow:["horizontal-tb", "ltr", 1, 2],
    wide:["vertical-lr", "rtl", 0, 1],
    zoom:["sideways-lr", "ltr", 1, 3],
    reset:["horizontal-tb", "rtl", 1, 3]
  }[name];
  text.style.writingMode = mode;
  text.style.direction = direction;
  const range = document.createRange();
  range.setStart(text.firstChild, from);
  range.setEnd(text.firstChild, to);
  getSelection().removeAllRanges();
  getSelection().addRange(range);
  const vertical = mode !== "horizontal-tb";
  const reverse = direction === "rtl" || mode === "sideways-lr";
  const start = 24 * (reverse ? 3 - to : from);
  sample("axis.selection-" + name, [start, 24 * (to - from)], () => {
    const rect = range.getBoundingClientRect(), root = text.getBoundingClientRect();
    return vertical ? [rect.y - root.y, rect.height] : [rect.x - root.x, rect.width];
  }, 1);
}

function perpendicularAnchors() {
  const parent = box("position:relative;display:flow-root;width:200px;height:100px",
    '<div style="width:20px;height:15px;margin:10px;anchor-name:--pin"></div>' +
    '<div style="position:absolute;left:anchor(--pin right,3px);top:anchor(--pin bottom,5px);' +
      'right:16px;bottom:11px"></div>');
  const pin = parent.firstChild, child = parent.lastChild;
  for (const axis of ["vertical-lr", "vertical-rl"]) {
    for (const dir of ["ltr","rtl"]) {
      child.style.writingMode = axis;
      child.dir = dir;
      sample("anchor.stretch-" + axis + "-" + dir, [30,25,154,64], () => metrics(child));
    }
  }
  pin.style.width = "45px";
  sample("anchor.stretch-resize", [55,25,129,64], () => metrics(child));
  child.style.width = "anchor-size(--pin width, 8px)";
  sample("anchor.stretch-inline-size", [55,25,45,64], () => metrics(child));
  pin.style.anchorName = "none";
  sample("anchor.stretch-size-fallback", [3,5,8,84], () => metrics(child));
  child.style.width = "auto";
  sample("anchor.stretch-fallback", [3,5,181,84], () => metrics(child));
}

function extended() {
  perpendicularAnchors();
  motionPaths();
  columnSlices();
  columnRows();
  const single = "display:grid;grid-template-columns:subgrid;grid-column:1/-1;";
  const tracks = "display:grid;width:96px;grid-template-columns:20px 40px 30px;gap:3px";
  const sub = (parent = tracks, style = "", content = "<i></i>") =>
    box(parent, '<div style="' + single + style + '">' + content + '</div>').firstChild;
  sample("grid.subgrid-clamp", [[66,30],[0,20],[23,73],[0,63],[66,30],[66,30],[0,96]], () => {
    const child = sub().firstChild;
    return ["17","-15","2/15","-15/-2","20/6","x","1/-1"].map(line => {
      child.style.gridColumn = line;
      return [x(child),w(child)];
    });
  });
  sample("grid.subgrid-row-clamp", [[66,30],[0,20],[23,73],[0,63]], () => {
    const child = sub(tracks + ";grid-template-rows:20px 40px 30px",
      "grid-template-rows:subgrid;grid-row:1/-1", "<div></div>").firstChild;
    return ["17","-15","2/15","-15/-2"].map(line => {
      child.style.gridRow = line;
      return [y(child),h(child)];
    });
  });
  sample("grid.subgrid-limits", [[0,1],[1,1],[127,1],[1023,1]], () =>
    [1,2,128,1024].map(count => {
      const child = sub("display:grid;grid-template-columns:repeat(" + count + ",1px)",
        "", '<i style="grid-column:32767"></i>').firstChild;
      return [x(child),w(child)];
    }));
  sample("grid.subgrid-large-gap", [0,400], () => {
    const child = sub("display:grid;width:400px;grid-template-columns:repeat(13,1fr)",
      "gap:10rem", '<i style="grid-column:1/-1"></i>').firstChild;
    return [x(child),w(child)];
  });
  sample("grid.subgrid-stretch-auto", [[0,65],[68,65],[136,65]], () =>
    Array.from(sub("display:grid;width:201px;grid-template-columns:auto auto auto;" +
      "justify-content:stretch;gap:3px", "", "<i></i><i></i><i></i>").children,
      item => [x(item),w(item)]));
  sample("grid.subgrid-stretch-self", [[10,10,80,80],[20,20,40,40]], () => {
    const grid = sub("display:grid;grid-template:100px/100px;width:100px",
      "grid-template-rows:subgrid;margin:10px;padding:10px;border:10px solid;place-self:end",
      "<div></div>");
    return [metrics(grid),metrics(grid.firstChild)];
  });
  for (const attribute of ["align-self","align-items"]) {
    sample("grid.last-baseline-" + attribute, [52,18], () => {
      const grid = box("display:grid;grid-template:70px/100px", '<i style="height:18px"></i>');
      const item = grid.firstChild;
      (attribute === "align-items" ? grid : item).style.setProperty(attribute,"last baseline");
      return [y(item),h(item)];
    });
  }
  sample("has.outer-ancestor",
    [[36,60,"0px","0px"],[80,0,"20px","24px"],[36,60,"0px","0px"]], () => {
      const root = box("", '<div class="ancestor-test"><div class="item"></div></div>');
      const card = root.firstChild;
      return ["","outer",""].map(value => {
        root.className = root.id = value;
        root.dataset.state = value ? "1" : "0";
        const style = getComputedStyle(card);
        return [w(card),h(card),style.marginLeft,style.marginRight];
      });
    });
  for (const position of ["static","relative","absolute"]) {
    sample("logical.flow-switch-" + position,
      [[80,55,0,0,12],[55,80,31,17,0],[55,80,0,24,0],[80,55,0,0,12]], () => {
        const root = box("inline-size:80px;block-size:55px;position:" + position,
          '<div style="width:24px;height:12px"></div><div style="width:14px;height:18px"></div>');
        return ["horizontal-tb","vertical-rl","vertical-lr","horizontal-tb"].map(value => {
          root.style.writingMode = value;
          return [w(root),h(root),x(root.firstChild),x(root.lastChild),y(root.lastChild)];
        });
      });
  }
  const modes = ["horizontal-tb","vertical-rl","vertical-lr"];
  for (const parentMode of modes) {
    for (const childMode of modes) {
      for (const direction of ["ltr","rtl"]) {
        const horizontal = childMode === "horizontal-tb";
        const left = horizontal ? direction === "ltr" : childMode === "vertical-lr";
        const top = horizontal || direction === "ltr";
        const key = [parentMode,childMode,direction].join(".");
        // The containing rectangle is 102 x 84 after the four unequal insets.
        // Both self edges must track the subject when the two axes differ.
        sample("logical.absolute." + key, [
          parentMode, childMode,
          [left ? 14 : 86,top ? 8 : 74,30,18],
          [left ? 86 : 14,top ? 74 : 8,30,18],
          [50,41,30,18],[14,8,102,84],
        ], () => {
          const root = box("position:relative;display:inline-block;width:126px;height:104px;" +
              "direction:rtl;writing-mode:" + parentMode,
            '<div style="position:absolute;inset:8px 10px 12px 14px">' +
            '<div style="width:30px;height:18px"></div></div>');
          const child = root.firstChild;
          child.style.writingMode = childMode;
          child.style.direction = direction;
          return [getComputedStyle(root).writingMode, getComputedStyle(child).writingMode,
            ...["self-start","self-end","center","stretch"].map(value => {
              child.style.placeSelf = value;
              return metrics(child);
            })];
        });
      }
    }
  }
  // Non-square boxes reveal transposed physical constraints. A static
  // position must also survive hoisting through a differently oriented
  // flex container into the outer positioned block.
  for (const mode of ["vertical-rl","vertical-lr"]) {
    for (const display of ["flex","inline-flex"]) {
      for (const direction of ["ltr","rtl"]) {
        const startX = mode === "vertical-rl" ? 106 : 0;
        const startY = direction === "ltr" ? 0 : 92;
        const reversed = [106-startX,92-startY,20,12];
        const start = [startX,startY,20,12];
        sample(["logical.flex",display,mode,direction].join("."), [
          mode,start,start,reversed,reversed,start,start
        ], () => {
          const host = box("position:relative;width:150px;height:120px",
            '<div><div style="width:20px;height:12px"></div>' +
            '<div style="position:absolute;width:20px;height:12px"></div></div>');
          const flex = host.firstChild;
          flex.style.cssText = "width:126px;height:104px;align-items:flex-start;display:" + display +
            ";writing-mode:" + mode + ";direction:" + direction;
          const output = [getComputedStyle(flex).writingMode];
          const compare = () => {
            output.push(metrics(flex.firstChild),metrics(flex.lastChild));
          };
          compare();
          flex.style.alignItems = "flex-end";
          flex.style.justifyContent = "flex-end";
          compare();
          flex.style.position = "relative";
          flex.style.flexDirection = "column-reverse";
          flex.style.alignItems = "flex-start";
          compare();
          return output;
        });
      }
    }
  }
  // Both grid items with physical track sizes and floats with definite
  // extents use their own axes for inner flex layout.
  for (const context of ["grid","left","right"]) {
    for (const mode of ["vertical-rl","vertical-lr"]) {
      for (const direction of ["ltr","rtl"]) {
        const start = [mode === "vertical-rl" ? 106 : 0,direction === "ltr" ? 0 : 92,20,12];
        const end = [106-start[0],92-start[1],20,12];
        sample(["logical.atomic",context,mode,direction].join("."), [
          mode,[context === "right" ? 54 : 0,0,126,104],start,start,end,end
        ], () => {
          const host = box("position:relative;width:180px;height:120px;" +
            (context === "grid" ? "display:grid;grid-template:104px / 126px" : "display:flow-root"),
            '<div><div style="width:20px;height:12px"></div>' +
            '<div style="position:absolute;width:20px;height:12px"></div></div>');
          const flex = host.firstChild;
          flex.style.cssText = "display:flex;position:relative;width:126px;height:104px;" +
            "writing-mode:" + mode + ";direction:" + direction +
            (context === "grid" ? "" : ";float:" + context);
          const result = [getComputedStyle(flex).writingMode,metrics(flex),
                          metrics(flex.firstChild),metrics(flex.lastChild)];
          flex.style.flexDirection = "row-reverse";
          flex.style.alignItems = "flex-end";
          return result.concat([metrics(flex.firstChild),metrics(flex.lastChild)]);
        });
      }
    }
  }
  // A cyclic percentage in the inline axis resolves against the final
  // size. Its intrinsic contribution can still come from the other axis.
  for (const mode of ["horizontal-tb", "vertical-rl", "vertical-lr"]) {
    for (const ratio of [2, 0.5, 1]) {
      for (const inline of ["auto", "100%"]) {
        const horizontal = mode === "horizontal-tb";
        const expected = size => {
          const pair = horizontal
            ? [(size - 40) * ratio, size - 40]
            : [size - 30, (size - 30) / ratio];
          return [...pair, ...pair];
        };
        sample(["logical.ratio",mode,ratio,inline].join("."), [expected(160),expected(180)], () => {
          const host = box("position:relative;width:160px;height:160px","<div><div></div></div>");
          const parent = host.firstChild;
          const child = parent.firstChild;
          parent.style.cssText = "position:absolute;inset:20px 15px;writing-mode:" + mode +
            ";place-self:" + (horizontal ? "stretch start" : "start stretch");
          child.style.cssText = "block-size:100%;min-width:5px;min-height:5px;inline-size:" +
            inline + ";aspect-ratio:" + ratio;
          const measure = () => [w(parent),h(parent),w(child),h(child)];
          const initial = measure();
          host.style.width = host.style.height = "180px";
          return [initial,measure()];
        });
      }
    }
  }
  sample("logical.absolute-static-center", [[49,-9,28,18],[49,31,28,18],[98,40,28,18]], () => {
    const host = box("position:relative;width:126px;height:80px",
      '<div style="position:absolute;place-self:center;width:28px;height:18px"></div>');
    const child = host.firstChild;
    const output = [metrics(child)];
    const first = document.createElement("div");
    first.style.height = "40px";
    host.prepend(first);
    output.push(metrics(child));
    child.style.placeSelf = "start end";
    output.push(metrics(child));
    return output;
  });
  // A positioned flex child uses its own writing direction for self-start.
  for (const mode of ["vertical-lr","vertical-rl"]) {
    for (const dir of ["ltr","rtl"]) {
      const edge = dir === "ltr" ? 0 : 166;
      sample(["logical.absolute-self",mode,dir].join("."),
        ["horizontal-tb",edge,166-edge], () => {
          const flex = box("position:relative;display:flex;width:200px;height:110px;writing-mode:" +
            mode, '<div style="position:absolute;writing-mode:horizontal-tb;width:34px;' +
            'height:24px;align-self:self-start;direction:' + dir + '"></div>');
          const item = flex.firstChild;
          const first = x(item);
          item.style.alignSelf = "self-end";
          return [getComputedStyle(item).writingMode,first,x(item)];
        });
    }
  }
  sample("logical.absolute-ratio-clamp", [[100,50],[80,50],[24,12]], () => {
    const host = box("position:relative;width:180px;height:70px",
      '<div style="position:absolute;inset:10px;aspect-ratio:2;place-self:stretch start"></div>');
    const item = host.firstChild;
    const measure = () => [w(item),h(item)];
    const initial = measure();
    item.style.maxWidth = "80px";
    const clamped = measure();
    host.style.height = "32px";
    return [initial,clamped,measure()];
  });
  // A perpendicular child's inline extent is a block constraint to the
  // parent. Only fit-content follows changes to available space.
  for (const [outer, inner] of [
    ["horizontal-tb","vertical-lr"], ["horizontal-tb","vertical-rl"],
    ["vertical-lr","horizontal-tb"], ["vertical-rl","horizontal-tb"],
  ]) {
    for (const [keyword, sizes] of [
      ["min-content",[60,60,60,60]],
      ["max-content",[140,140,140,140]],
      ["fit-content",[92,60,140,92]],
    ]) {
      sample(["logical.intrinsic",outer,inner,keyword].join("."), [inner,sizes], () => {
        const host = box("width:180px;height:180px;writing-mode:" + outer + ";font:0/0 monospace",
          '<div style="writing-mode:' + inner + ';inline-size:' + keyword + '">' +
          [32,48,60].map(n => '<span style="display:inline-block;inline-size:' + n +
            'px;block-size:12px"></span>').join("<wbr>") + '</div>');
        const item = host.firstChild;
        return [getComputedStyle(item).writingMode, [92,32,180,92].map(available => {
          host.style.blockSize = available + "px";
          return inner === "horizontal-tb" ? w(item) : h(item);
        })];
      });
    }
  }
  // A transferred ratio is only the lower bound for visible overflow.
  // Exercise both content changes and a return to the original size.
  for (const mode of ["horizontal-tb","vertical-lr","vertical-rl"]) {
    const horizontal = mode === "horizontal-tb";
    const read = horizontal ? w : h;
    for (const [name, style, expected] of [
      ["auto","",[100,50,76,100]],
      ["capped","max-inline-size:80px",[80,50,76,80]],
      ["zero","min-inline-size:0",[50,50,50,50]],
      ["min","min-inline-size:64px",[64,64,64,64]],
      ["clip","overflow:clip",[100,50,76,100]],
      ["hidden","overflow:hidden",[50,50,50,50]],
      ["flow","display:flow-root",[100,50,76,100]],
    ]) {
      sample(["logical.ratio-minimum",mode,name].join("."), expected, () => {
        const host = box("inline-size:fit-content;writing-mode:" + mode,
          '<div style="block-size:100px;aspect-ratio:' + (horizontal ? "1/2" : "2/1") +
          ';' + style + '"><div></div></div>');
        return [100,30,76,100].map(width => {
          host.firstChild.firstChild.style.inlineSize = width + "px";
          return read(host);
        });
      });
    }
  }
  // Inter-element spaces at font-size:0 must not add a glyph advance
  // or force an extra line when two atomic boxes fit exactly.
  for (const mode of ["vertical-lr", "vertical-rl"]) {
    const left = n => mode === "vertical-lr" ? n : 0;
    sample("logical.zero-font." + mode, [
      [36,60,left(24),0], [24,90,left(12),30], [24,120,left(12),0],
      [12,150,0,120], [36,60,left(24),0]
    ], () => {
      const host = box("width:240px;height:60px", "<div></div>");
      const item = host.firstChild;
      item.style.cssText = "font:0/0 monospace;writing-mode:" + mode;
      item.innerHTML =
        '<i style="display:inline-block;vertical-align:top;width:12px;height:30px"></i> '.repeat(5);
      return [60,90,120,180,60].map(height => {
        host.style.height = height + "px";
        return [w(item), h(item), x(item.lastElementChild), y(item.lastElementChild)];
      });
    });
  }
  sample("logical.vertical-percentages", [[60,0,60,20],[60,0,60,25],[60,0,60,20]], () => {
    const root = box("width:120px;writing-mode:vertical-rl",
      '<div style="width:50%;height:25%"></div>');
    return [80,100,80].map(height => {
      root.style.height = height + "px";
      return metrics(root.firstChild);
    });
  });
  byId("board").insertAdjacentHTML("beforeend",
    '<div id="edgeGrid"><div><i></i></div></div>' +
    '<div id="flow"><div></div></div><div id="baseline"><i></i></div>');
}

function geometry() {
  sample("flex.grow-gap", [80, 92, 160], () => {
    const {children: [a,b]} = box("display:flex;width:252px;gap:12px",
      '<i style="flex:1"></i><i style="flex:2"></i>');
    return [w(a),x(b),w(b)];
  });
  sample("flex.shrink", [116.667, 83.333], () => {
    const el = box("display:flex;width:200px", '<i style="flex:0 1 150px"></i><i style="flex:0 2 150px"></i>');
    return Array.from(el.children, w);
  });
  sample("flex.wrap-order", [0, 20, 56, 0], () => {
    const el = box("display:flex;flex-wrap:wrap;width:120px;gap:8px 6px",
      '<i style="order:1;width:50px"></i><i style="width:50px"></i><i style="width:50px"></i>');
    const [a,,c] = el.children;
    return [x(a), y(a), x(c), y(c)];
  });
  sample("grid.fractional", [60, 54, 108, 132], () => {
    const el = box("display:grid;width:240px;grid-template-columns:60px 1fr minmax(20px,2fr);gap:9px",
      "<i></i><i></i><i></i>");
    return [...Array.from(el.children,w), x(el.lastChild)];
  });
  sample("grid.auto-fit", [100, 100], () => {
    const el = box("display:grid;width:210px;grid-template-columns:repeat(auto-fit,minmax(50px,1fr));gap:10px",
      "<i></i><i></i>");
    return Array.from(el.children,w);
  });
  sample("grid.subgrid-columns", [61, 67, 110, 183, 35], () => {
    const el = box("display:grid;width:218px;grid-template-columns:61px 2fr 35px;gap:6px",
      '<div style="grid-column:1/-1;display:grid;grid-template-columns:subgrid"><i></i><i></i><i></i></div>');
    const [a,b,c] = el.firstChild.children;
    return [w(a),x(b),w(b),x(c),w(c)];
  });
  subgrids();
  sample("container.named-resize", [88, 14, 88], () => {
    const el = box("width:220px;container:card / inline-size", '<i class="base"></i>');
    return [220,160,240].map(width => { el.style.width = width + "px"; return w(el.firstChild); });
  });
  sample("container.units", [55, 110], () => {
    const el = box("width:220px;container-type:inline-size", '<i style="width:25cqw"></i><i style="width:50cqi"></i>');
    return Array.from(el.children,w);
  });
  sample("cascade.nesting", 77, () => w(box("", "<i></i>", "nested").firstChild));
  sample("cascade.layers", 84, () => w(box("", "", "cascade")));
  sample("selector.has-static", [true,104], () => {
    const el = box("", '<i class="active"></i>', "rel");
    return [el.matches(":has(> .active)"), w(el)];
  });
  sample("selector.has-live", [46,104,46], () => {
    const el = box("", "<i></i>", "rel");
    return ["","active",""].map(name => { el.firstChild.className = name; return w(el); });
  });
  sample("selector.has-sibling", [18,63,18], () => {
    const el = box("", "<i></i><i></i>", "adjacent");
    return ["","active",""].map(name => { el.lastChild.className = name; return w(el.firstChild); });
  });
  sample("selector.has-sibling-insert", [18,63,18], () => {
    const el = box("", "<i></i><i></i>", "adjacent");
    const first = el.firstChild;
    const before = w(first);
    const inserted = document.createElement("i");
    inserted.className = "active";
    el.insertBefore(inserted, el.lastChild);
    const after = w(first);
    inserted.remove();
    return [before, after, w(first)];
  });
  sample("selector.has-indexed-subject", [22,68,91,68,22], () => {
    const el = box("", '<div class="indexed"></div><b></b>');
    const parent = el.firstChild;
    const read = () => w(el.lastChild);
    const results = [read()];
    parent.innerHTML = '<i class="active"></i>';
    results.push(read());
    parent.prepend(document.createElement("i"));
    results.push(read());
    parent.lastChild.remove();
    results.push(read());
    parent.replaceChildren();
    return [...results, read()];
  });
  sample("selector.has-insert", [46,104,46], () => {
    const el = box("", "", "rel");
    const values = [w(el)];
    el.innerHTML = '<i class="active"></i>';
    values.push(w(el));
    el.firstChild.remove();
    return [...values, w(el)];
  });
  sample("selector.has-insert-deep", [42,74,42], () => {
    const el = box("", "<span></span><div></div>", "parent");
    const target = el.firstChild;
    const before = w(el.lastChild);
    target.innerHTML = '<i data-state="on"></i>';
    const after = w(el.lastChild);
    target.firstChild.remove();
    return [before, after, w(el.lastChild)];
  });
  sample("selector.has-state", [42,63,42], () => {
    const el = box("", '<span><input type="checkbox"></span><div></div>', "parent");
    const input = el.querySelector("input");
    return [false,true,false].map(v => { input.checked = v; return w(el.lastChild); });
  });
  sample("selector.has-descendant", [42,74,42], () => {
    const el = box("", "<span><span><i></i></span></span><div></div>", "parent");
    const target = el.querySelector("i");
    return ["off","on","off"].map(v => { target.setAttribute("data-state", v); return w(el.lastChild); });
  });
  sample("selector.has-non-subject", [42,87,42], () => {
    const el = box("", '<div class="parent"><div></div></div><div></div>');
    return ["","enabled",""].map(name => { el.lastChild.className = name; return w(el.firstChild.firstChild); });
  });
  sample("selector.nth-of", [18,18,52], () => Array.from(box("",
    '<i class="item"></i><i></i><i class="item"></i>', "filtered").children,w));
  sample("selector.nth-of-live", [52,18,52], () => {
    const el = box("", '<i class="item"></i><i></i><i class="item"></i>', "filtered");
    return ["","item",""].map(name => { el.children[1].className = name; return w(el.lastChild); });
  });
  sample("selector.is-where", 61, () => {
    const el = box("", "<i></i>");
    const style = document.createElement("style");
    style.textContent = "#probe :is(i){width:61px} #probe :where(i){width:12px}";
    el.appendChild(style);
    return w(el.firstChild);
  });
  sample("logical.rtl-margin", [132,48], () => {
    const el = box("direction:rtl;width:200px", '<i style="inline-size:48px;margin-inline-start:20px"></i>');
    return [x(el.firstChild),w(el.firstChild)];
  });
  sample("logical.vertical-rl", [44,100], () => {
    const el = box("writing-mode:vertical-rl;inline-size:100px;block-size:44px");
    return [w(el),h(el)];
  });
  sample("logical.vertical-flow", [52,92,30,0], () => {
    const el = byId("vertical");
    return [w(el),h(el),x(el.firstChild),x(el.lastChild)];
  });
  sample("logical.vertical-inline", true, () => {
    const el = box("writing-mode:vertical-rl;font:16px monospace", "<span>abcdef</span>");
    return h(el.firstChild) > 2 * w(el.firstChild);
  });
  sample("logical.vertical-lr", [42,96], () => {
    const el = box("writing-mode:vertical-lr;inline-size:96px;block-size:42px");
    return [w(el),h(el)];
  });
  sample("logical.vertical-style", [true,"vertical-rl"], () =>
    [CSS.supports("writing-mode","vertical-rl"), getComputedStyle(byId("vertical")).writingMode]);
  sample("logical.vertical-document", ["vertical-rl",52,92,30,0], () => {
    const frame = byId("documentFlow").contentWindow;
    const el = frame.document.querySelector("section");
    return [frame.getComputedStyle(el).writingMode,w(el),h(el),x(el.firstChild),x(el.lastChild)];
  });
  sample("logical.vertical-switch", [[92,52],[52,92],[52,92]], () => {
    const doc = byId("documentFlow").contentDocument;
    const el = doc.querySelector("section");
    return ["horizontal-tb","vertical-lr","vertical-rl"].map(mode => {
      doc.documentElement.style.setProperty("writing-mode", mode);
      return [w(el),h(el)];
    });
  });
  sample("sizing.aspect-ratio", [160,100], () => {
    const el = box("width:160px;aspect-ratio:8 / 5");
    return [w(el),h(el)];
  });
  sample("sizing.border-box", [128,120,64,56,"128px","64px"], () => {
    const el = box("box-sizing:border-box;width:128px;height:64px;padding:10px;border:4px solid");
    const style = getComputedStyle(el);
    return [w(el),el.clientWidth,h(el),el.clientHeight,style.width,style.height];
  });
  sample("sizing.clamp-var", 92, () => w(box("width:200px;--gap:8px",
    '<i style="width:clamp(64px,calc(50% - var(--gap)),96px)"></i>').firstChild));
  sample("sizing.css-zoom", [120, 60, 80], () => {
    const el = box("zoom:1.5;width:80px;height:40px");
    return [w(el),h(el),el.offsetWidth];
  });
  sample("sizing.nested-zoom", [200,60,100,60], () => {
    const el = box("width:100px;zoom:2", '<div style="zoom:50%;width:60px"></div>');
    return [w(el),w(el.firstChild),el.offsetWidth,el.firstChild.offsetWidth];
  });
  sample("sizing.live-zoom", [64,96,32,64], () => {
    const el = box("width:64px");
    return [1,1.5,0.5,1].map(value => { el.style.zoom = value; return w(el); });
  });
  sample("sizing.zoom-hit-test", true, () => document.elementFromPoint(427,260) === byId("zoomBox").firstChild);
  sample("sizing.zoom-style", ["1.5","1.5",120], () => {
    const el = box("width:80px");
    el.style.setProperty("zoom","1.5");
    return [el.style.zoom, el.style.getPropertyValue("zoom"), w(el)];
  });
  sample("sizing.zoom-box", [86,46,84,44,84,44], () => {
    const el = box("zoom:2;width:80px;height:40px;padding:2px;border:1px solid");
    return [el.offsetWidth,el.offsetHeight,el.clientWidth,el.clientHeight,el.scrollWidth,el.scrollHeight];
  });
  sample("sizing.zoom-position", [12,8,24,16], () => {
    const el = box("zoom:2;position:relative", '<div style="position:absolute;left:12px;top:8px"></div>');
    const child = el.firstChild;
    return [child.offsetLeft,child.offsetTop,x(child),y(child)];
  });
  sample("sizing.current-zoom", [1.5,3,1], () => {
    const el = box("zoom:1.5", '<div style="zoom:2"></div>');
    const detached = document.createElement("div");
    detached.style.setProperty("zoom","2");
    return [el.currentCSSZoom, el.firstChild.currentCSSZoom, detached.currentCSSZoom];
  });
  sample("sizing.zoom-scroll", [50,20,100,40], () => {
    const el = box("zoom:2;width:80px;height:40px;overflow:hidden",
      '<div style="width:220px;height:110px"></div>');
    el.scrollLeft = 50;
    el.scrollTop = 20;
    return [el.scrollLeft,el.scrollTop,-x(el.firstChild),-y(el.firstChild)];
  });
  sample("sizing.zoom-computed", ["80px","12px","8px"], () => {
    const el = box("zoom:2;width:80px;font-size:12px;padding:8px");
    const style = getComputedStyle(el);
    return [style.width,style.fontSize,style.paddingLeft];
  });
  sample("sizing.zoom-grid", ["32px 64px","4px","12px"], () => {
    const el = box("zoom:2;position:relative;top:4px;margin:12px;display:grid;width:96px;grid-template-columns:1fr 2fr");
    const style = getComputedStyle(el);
    return [style.gridTemplateColumns,style.top,style.marginLeft];
  });
  sample("sizing.zoom-line-height", ["20px","24px","20px"], () => {
    const el = box("zoom:2;font-size:12px;line-height:20px",
      '<div style="line-height:2"></div><div style="line-height:1lh"></div>');
    return [el,el.firstChild,el.lastChild].map(item => getComputedStyle(item).lineHeight);
  });
  sample("sizing.zoom-border-keywords", ["1px","3px","5px","3px",92], () => {
    const el = box("zoom:2;width:40px;border-style:solid;border-width:thin medium thick;outline:medium solid");
    const s = getComputedStyle(el);
    return [s.borderTopWidth,s.borderRightWidth,s.borderBottomWidth,s.outlineWidth,w(el)];
  });
  sample("sizing.zoom-initial", ["3px","3px",92,92], () => {
    const el = box("zoom:2", '<div style="width:40px;border-style:solid"></div>' +
      '<div style="width:40px;border-style:solid;border-width:initial"></div>');
    return [getComputedStyle(el.firstChild).borderLeftWidth,
      getComputedStyle(el.lastChild).borderLeftWidth,w(el.firstChild),w(el.lastChild)];
  });
  sample("sizing.zoom-scrollby", [52,28,78,42], () => {
    const el = box("zoom:1.5;width:80px;height:40px;overflow:hidden",
      '<div style="width:220px;height:110px"></div>');
    el.scrollTo(44,18);
    el.scrollBy({left:8,top:10});
    return [el.scrollLeft,el.scrollTop,-x(el.firstChild),-y(el.firstChild)];
  });
  sample("position.absolute-inset", [20,8,170,80], () => metrics(box(
    "position:relative;width:200px;height:100px", '<div style="position:absolute;inset:8px 10px 12px 20px"></div>').firstChild));
  sample("position.fixed-transform", [22,10,56,34], () => metrics(byId("positioned").firstChild));
  sample("transform.scale", [0,0,120,60], () => metrics(box("width:80px;height:40px;transform:scale(1.5);transform-origin:0 0")));
  sample("transform.individual", [10,6,80,40], () => metrics(box(
    "width:40px;height:20px;translate:10px 6px;scale:2;transform-origin:0 0")));
  sample("scroll.clamp", [42,80,0], () => {
    const el = box("height:80px;overflow:auto", '<div style="height:160px"></div>');
    return [42,200,-2].map(value => { el.scrollTop = value; return el.scrollTop; });
  });
  sample("scroll.overflow-clip", 0, () => {
    const el = box("height:80px;overflow:clip", '<div style="height:160px"></div>');
    el.scrollTop = 30;
    return el.scrollTop;
  });
  probe.replaceChildren();
}

async function stage(name) {
  const paint = {initial:"8141ce", narrow:"f5713a", wide:"3178b0", zoom:"57d832", reset:"d82a2a"};
  byId("relation").firstChild.className = ["narrow","zoom"].includes(name) ? "hot" : "";
  if (location.hash === "#extended") {
    const changed = ["narrow","zoom"].includes(name);
    if (name !== "done") {
      clipPaths(name, changed);
      gapRules(name, changed);
      gapJunctions(changed);
      gapLists(name, changed);
      verticalText(name);
      selectionPaint(name);
      let columns = byId("wrapRules");
      if (!columns) {
        columns = document.createElement("div");
        columns.id = "wrapRules";
        columns.style.cssText = "top:509px;left:486px;width:88px;columns:3 / 10px;gap:8px;column-fill:auto;" +
          "column-rule:4px solid #1569d4;row-rule:4px solid #c42255";
        columns.innerHTML = '<div style="height:10px"></div>'.repeat(6);
        byId("board").appendChild(columns);
      }
      columns.style.rowRuleBreak = changed ? "intersection" : "none";
      let slices = byId("splitPaint");
      if (!slices) {
        slices = document.createElement("div");
        slices.id = "splitPaint";
        slices.style.cssText = "top:509px;left:600px;width:88px;height:28px;columns:3 / 10px;gap:8px;column-fill:auto";
        slices.innerHTML = '<div style="background:#18b875"></div>';
        byId("board").appendChild(slices);
      }
      slices.firstChild.style.height = changed ? "24px" : "50px";
      sample("columns.split-hit-" + name, true, () =>
        document.elementFromPoint(640, 530) === (changed ? slices : slices.firstChild));
    }
    byId("edgeGrid").firstChild.firstChild.style.gridColumn = changed ? "-15" : "17";
    byId("flow").style.writingMode = changed ? "vertical-lr" : "vertical-rl";
  }
  if (paint[name]) byId("phase").style.background = "#" + paint[name];
  const response = await fetch("/results", {method:"POST", body:JSON.stringify({
    stage:name, paint:paint[name], cases:cases.splice(0), viewport:[innerWidth,innerHeight,devicePixelRatio]
  })});
  if (!response.ok) throw Error("Harness stopped at " + name);
}

async function run() {
  geometry();
  if (location.hash === "#extended") {
    extended();
    await fontSizeAdjust();
  }
  byId("scroller").scrollTop = 60;
  await wait(180);
  sample("scroll.sticky", [60,6], () => [byId("scroller").scrollTop, y(byId("sticky"))]);
  sample("grid.areas", [52,34,100,40], () => metrics(byId("grid").lastElementChild));
  sample("clip.hit-test", false, () => byId("clip").contains(document.elementFromPoint(298,62)));
  sample("stack.hit-test", true, () => document.elementFromPoint(254,162) === byId("stack").firstChild);
  if (location.hash === "#extended") {
    // The driver can dispatch the click before the browser delivers it.
    // A late click clears the range created by the first ::selection test.
    const focused = new Promise(resolve => addEventListener("click", resolve, {once:true}));
    byId("phase").style.background = "#ad19e2";
    await fetch("/results", {method:"POST",
      body:JSON.stringify({stage:"focus", paint:"ad19e2"})});
    await Promise.race([focused, wait(3000).then(() => { throw Error("Focus click not delivered"); })]);
  }
  await stage("initial");
  for (const name of ["narrow","wide","zoom","reset"]) {
    // Window manager and page zoom notifications arrive independently of
    // the server's response. Bound the wait without masking stale geometry.
    const until = performance.now() + 3000;
    const targetWidth = {narrow:760, wide:1260, zoom:1145, reset:1260}[name];
    while (Math.abs(innerWidth - targetWidth) > 1 && performance.now() < until) await wait(40);
    await wait(120);
    sample("media." + name, name === "narrow" ? [true,138] : [false,72],
      () => [matchMedia("(max-width: 900px)").matches, w(byId("responsive"))]);
    sample("viewport." + name, [innerWidth,innerHeight], () => {
      const el = box("width:100vw;height:100vh");
      return [w(el),h(el)];
    },1);
    sample("viewport.dynamic-" + name, [innerWidth,innerHeight], () => {
      const el = box("width:100dvw;height:100dvh");
      return [w(el),h(el)];
    },1);
    await stage(name);
  }
  await stage("done");
}

window.addEventListener("load", () => run().catch(err =>
  fetch("/results", {method:"POST", body:JSON.stringify({stage:"error",error:String(err)})})));
