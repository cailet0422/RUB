// ASCII source, independent of the enclosing document's byte encoding.
(function () {
  var rows = [], opts = window.fixture;
  function id(name) { return document.getElementById(name); }
  function css(name) { return getComputedStyle(id(name)); }
  function check(test, expected, measure) {
    try {
      var actual = measure();
      rows.push({test: test, expected: expected, actual: actual === undefined ? "(undefined)" : actual,
                 passed: actual === expected});
    } catch (error) {
      rows.push({test: test, expected: expected, error: String(error), passed: false});
    }
  }
  var suites = {
    mode: function () {
      var quirks = opts.mode === "quirks", standards = opts.mode === "standards";
      check("compatMode", quirks ? "BackCompat" : "CSS1Compat", function () { return document.compatMode; });
      check("scrollingElement", quirks ? "BODY" : "HTML", function () { return document.scrollingElement.tagName; });
      check("class-case", quirks ? 31 : 0, function () { return id("unitless").offsetHeight; });
      check("unitless-length", quirks ? 113 : 200, function () { return id("unitless").offsetWidth; });
      check("hashless-color", quirks ? "rgb(18, 52, 86)" : "rgb(1, 2, 3)", function () { return css("unitless").color; });
      check("inline-img-line-height", standards ? 36 : 16, function () { return id("measure").offsetHeight; });
      check("table-img-line-height", standards ? 36 : 16, function () { return id("cell").offsetHeight; });
    },
    hints: function () {
      check("body-bgcolor", "rgb(255, 238, 221)", function () { return getComputedStyle(document.body).backgroundColor; });
      check("body-text", "rgb(18, 52, 86)", function () { return getComputedStyle(document.body).color; });
      check("marginwidth", "26px", function () { return getComputedStyle(document.body).marginLeft; });
      check("marginheight", "21px", function () { return getComputedStyle(document.body).marginTop; });
      check("body-link", "rgb(1, 2, 172)", function () { return css("link").color; });
      check("font-color", "rgb(204, 51, 0)", function () { return css("font").color; });
      check("font-face", "monospace", function () { return css("font").fontFamily; });
      check("font-size", true, function () { return parseFloat(css("font").fontSize) > parseFloat(getComputedStyle(document.body).fontSize); });
      check("center-block", 118, function () { return id("block").offsetLeft - id("center").offsetLeft; });
      check("image-size", "96x36", function () { return id("photo").width + "x" + id("photo").height; });
      check("image-hspace", "14px", function () { return css("photo").marginLeft; });
      check("image-vspace", "7px", function () { return css("photo").marginTop; });
      check("image-border", "3px", function () { return css("photo").borderLeftWidth; });
      check("image-float", "right", function () { return css("float").cssFloat; });
      check("hr-align", 0, function () { return id("line").offsetLeft - id("center").offsetLeft; });
      check("hr-size", 6, function () { return id("line").offsetHeight; });
      check("ordered-type", "upper-alpha", function () { return css("ordered").listStyleType; });
      check("unordered-type", "square", function () { return css("unordered").listStyleType; });
      check("pre-space", "pre", function () { return css("pre").whiteSpace; });
    },
    mutations: function () {
      var body = document.body, img = id("edge"), anchor = id("first");
      function margins() {
        var style = getComputedStyle(body);
        return [style.marginTop,style.marginRight,style.marginBottom,style.marginLeft].join("/");
      }
      function border() {
        var style = css("edge");
        return [style.borderTopWidth,style.borderRightWidth,style.borderBottomWidth,style.borderLeftWidth].join("/");
      }
      check("margin-alias", "20px/26px/20px/26px", margins);
      body.setAttribute("marginwidth", "33");
      body.setAttribute("marginheight", "30");
      check("margin-precedence", "30px/33px/30px/33px", margins);
      body.style.marginLeft = "4px";
      check("margin-cascade", "30px/33px/30px/4px", margins);
      body.removeAttribute("marginheight"); body.removeAttribute("marginwidth");
      check("margin-remove", "20px/26px/20px/4px", margins);
      img.setAttribute("border", "4");
      check("border-width", "4px/4px/4px/4px", border);
      check("border-style", "solid", function () { return css("edge").borderLeftStyle; });
      img.style.borderLeft = "9px dotted red";
      check("border-cascade", "4px/4px/4px/9px", border);
      img.removeAttribute("border");
      check("border-remove", "0px/0px/0px/9px", border);
      img.style.borderLeft = ""; img.setAttribute("border", "0");
      check("zero-border", "0px/0px/0px/0px", border);
      check("zero-border-style", "solid", function () { return css("edge").borderLeftStyle; });
      var list = document.anchors;
      check("anchors-initial", 1, function () { return list.length; });
      anchor.setAttribute("name", "changed");
      check("anchors-insert", 2, function () { return list.length; });
      id("second").removeAttribute("name");
      check("anchors-remove", true, function () { return list.length === 1 && list[0] === anchor; });
    },
    obsolete: function () {
      check("big", true, function () { return parseFloat(css("big").fontSize) > 20; });
      check("small", true, function () { return parseFloat(css("small").fontSize) < 20; });
      check("teletype", "monospace", function () { return css("teletype").fontFamily; });
      check("strike", "line-through", function () { return css("strike").textDecorationLine; });
      check("underline", "underline", function () { return css("under").textDecorationLine; });
      check("nobr", "nowrap", function () { return css("nobr").whiteSpace; });
      check("xmp-rawtext", "<b>literal</b> &amp;", function () { return id("xmp").textContent; });
      check("listing-space", "pre", function () { return css("listing").whiteSpace; });
      check("dir-list", "list-item", function () { return getComputedStyle(id("directory").firstElementChild).display; });
      check("isindex-no-form", 0, function () { return id("isindex").getElementsByTagName("form").length; });
    },
    table: function () {
      check("table-width", 400, function () { return id("table").offsetWidth; });
      check("table-align", 100, function () { return id("table").offsetLeft - id("frame").offsetLeft; });
      check("table-bgcolor", "rgb(238, 255, 221)", function () { return css("table").backgroundColor; });
      check("row-bgcolor", "rgb(17, 34, 51)", function () { return css("row").backgroundColor; });
      check("cell-bgcolor", "rgb(51, 51, 102)", function () { return css("cell2").backgroundColor; });
      check("cellpadding", "6px", function () { return css("cell1").paddingLeft; });
      check("cellspacing", 9, function () {
        return id("cell2").getBoundingClientRect().left - id("cell1").getBoundingClientRect().right;
      });
      check("table-border", "2px", function () { return css("table").borderTopWidth; });
      check("cell-border", "1px", function () { return css("cell1").borderTopWidth; });
      check("cell-height", true, function () { return id("cell2").offsetHeight >= 81; });
      check("cell-align", true, function () {
        return id("cell1").getBoundingClientRect().right - id("mark").getBoundingClientRect().right <= 8;
      });
      check("cell-valign", "bottom", function () { return css("cell2").verticalAlign; });
      check("cell-nowrap", "nowrap", function () { return css("cell1").whiteSpace; });
      check("caption-align", "bottom", function () { return css("caption").captionSide; });
      check("implied-tbody", "TBODY", function () { return id("row").parentNode.tagName; });
      check("colspan", 2, function () { return id("wide").colSpan; });
      check("implicit-end", 2, function () { return id("table").rows.length; });
      check("foster-parent", "before", function () { return id("outside").firstChild.nodeValue; });
    },
    forms: function () {
      var form = id("form"), city = id("city");
      check("document-forms", true, function () { return document.forms.legacy === form; });
      check("document-form", true, function () { return document.legacy === form; });
      check("form-name", true, function () { return form.user === id("userid"); });
      check("form-elements", true, function () { return form.elements.namedItem("user") === id("userid"); });
      check("image-excluded", 7, function () { return form.elements.length; });
      check("label-control", true, function () { return id("label").control === id("userid"); });
      check("radio-value", "second", function () { return form.choice.value; });
      check("selected-index", 1, function () { return city.selectedIndex; });
      check("selected-value", "2", function () { return city.value; });
      check("option-constructor", "Third", function () { city.add(new Option("Third", "3")); return city.options[2].text; });
      check("multiline", "line1\nline2", function () { return id("memo").value; });
      check("reset", "initial:2:true", function () {
        id("userid").value = "new"; city.selectedIndex = 0; id("box").checked = false;
        form.reset(); return id("userid").value + ":" + city.value + ":" + id("box").checked;
      });
      check("inline-event", "button-click", function () { id("button").click(); return window.legacyClick; });
    },
    dom: function () {
      check("document-write", "parser", function () { return id("written").textContent; });
      check("images", true, function () { return document.images.logo === id("photo"); });
      check("named-photo", true, function () { return document.logo === id("photo"); });
      check("window-id", true, function () { return window.namedById === id("namedById"); });
      check("anchors", true, function () { return document.anchors.target === id("anchor"); });
      check("links", true, function () { return document.links[0] === id("jump"); });
      // An absent property also tests falsy. A real HTMLAllCollection must
      // support lookup while implementing the special HTMLDDA conversion.
      check("all-named", true, function () {
        var all = document.all;
        return all !== undefined && !all && typeof all === "undefined" && all.namedItem("clicker") === id("clicker");
      });
      check("live-elements", 1, function () {
        var list = id("live").getElementsByTagName("em"); id("live").innerHTML = "<em>test</em>"; return list.length;
      });
      check("dom0-cancel", false, function () {
        var event = document.createEvent("Event"); event.initEvent("click", true, true);
        id("clicker").onclick = function () { return false; }; return id("clicker").dispatchEvent(event);
      });
      check("window-event", true, function () {
        var same = false;
        id("clicker").onclick = function (event) { same = event === window.event && event.srcElement === this; };
        id("clicker").click(); return same;
      });
      check("document-cookie", true, function () {
        document.cookie = "legacy=ok; Path=/; SameSite=Lax"; return document.cookie.indexOf("legacy=ok") >= 0;
      });
    },
    external: function () {
      check("default-script-encoding", opts.text, function () { return window.inheritedScript; });
      check("explicit-script-encoding", opts.text, function () { return window.charsetScript; });
      check("stylesheet-encoding", "7px", function () { return css("sample").letterSpacing; });
      check("invalid-label", "5px", function () { return css("sample").wordSpacing; });
      check("bom-before-transport", "9px", function () { return css("sample").paddingLeft; });
      check("transport-before-charset", "8px", function () { return css("sample").paddingRight; });
      check("charset-before-doc", "6px", function () { return css("sample").paddingTop; });
      check("link-query-encoding", "?q=" + opts.query, function () { return id("query").search; });
    },
    imports: function () {
      check("parent-charset", "17px", function () { return css("sample").marginLeft; });
      check("nested-charset", "18px", function () { return css("sample").marginRight; });
      check("transport-override", "19px", function () { return css("sample").marginTop; });
      check("new-parent-charset", "20px", function () { return css("sample").marginBottom; });
    },
    bodyless: function () {
      check("xml-no-body", true, function () {
        var doc = id("xml").contentDocument;
        doc.documentElement.setAttribute("link", "red");
        doc.documentElement.getBoundingClientRect();
        return doc.documentElement.nodeName === "root" && doc.body === null;
      });
      check("html-new-body", "rgb(5, 88, 9)", function () {
        var doc = id("other").contentDocument;
        var link = doc.createElement("a");
        link.href = "#other";
        doc.body.appendChild(link);
        doc.defaultView.getComputedStyle(link).color;
        var replacement = doc.createElement("body");
        replacement.setAttribute("link", "#055809");
        replacement.appendChild(link);
        doc.body = replacement;
        return doc.defaultView.getComputedStyle(link).color;
      });
    },
    restyle: function () {
      var bulk = id("bulk");
      bulk.innerHTML = new Array(501).join('<a href="#top">x</a> ');
      bulk.offsetHeight;
      var start = performance.now();
      for (var i = 0; i < 200; i++) {
        document.body.setAttribute("link", i % 2 === 0 ? "blue" : "#cc0022");
      }
      check("batched-hints", "rgb(204, 0, 34)", function () {
        return getComputedStyle(bulk.lastElementChild).color;
      });
      rows[rows.length - 1].elapsed_ms = performance.now() - start;
    },
    linkColor: async function () {
      check("anchor-no-href", "rgb(18, 52, 86)", function () { return css("unlinked").color; });
      check("css-author", "rgb(204, 51, 0)", function () { return css("styled").color; });
      check("link-color", "rgb(18, 103, 52)", function () { return css("plain").color; });
      check("lang-color", "rgb(18, 103, 52)", function () { return css("korean").color; });
      check("lang-selector", true, function () { return id("korean").matches(":lang(ko)"); });
      document.body.setAttribute("link", "red");
      document.body.setAttribute("link", "#cc0022");
      await new Promise(function (done) { requestAnimationFrame(function () { requestAnimationFrame(done); }); });
      check("dynamic-color", "rgb(204, 0, 34)", function () { return css("plain").color; });
      check("lang-color-changed", "rgb(204, 0, 34)", function () { return css("korean").color; });
      check("css-after-change", "rgb(204, 51, 0)", function () { return css("styled").color; });
      id("plain").removeAttribute("href");
      check("remove-href", "rgb(18, 52, 86)", function () { return css("plain").color; });
      id("unlinked").setAttribute("href", "#second");
      check("set-href", "rgb(204, 0, 34)", function () { return css("unlinked").color; });
      document.body.removeAttribute("link");
      check("remove-color", true, function () { return css("unlinked").color !== "rgb(204, 0, 34)"; });
    },
    charset: function () {
      check("link-before-document", "4px", function () { return css("sample").paddingBottom; });
    },
    frame: async function () {
      var receiver = id("receiver").contentWindow;
      check("named-access", true, function () { return frames.result === receiver; });
      var target = await new Promise(function (resolve) {
        var timeout = setTimeout(function () { resolve("frame load timed out"); }, 3000);
        addEventListener("message", function (event) {
          if (event.origin !== location.origin || event.data !== "result") return;
          clearTimeout(timeout);
          resolve(event.source === receiver ? "frame" : "other window");
        });
        setTimeout(function () { id("sender").submit(); }, 0);
      });
      check("target", "frame", function () { return target; });
    },
    echo: function () {
      var pairs = opts.received.split("&");
      check("method", opts.method, function () { return opts.actualMethod; });
      check("encoded-query", "q=" + opts.encoded, function () { return pairs[0]; });
      check("charset-name", "_charset_=" + opts.charset, function () { return pairs[1]; });
      check("textarea-crlf", "t=1%0D%0A2", function () { return pairs[2]; });
    },
    encoding: function () {
      check("characterSet", opts.encoding, function () { return document.characterSet; });
      check("text", opts.text, function () { return id("text").textContent; });
    }
  };
  addEventListener("load", async function () {
    if (opts.suite === "submit") {
      setTimeout(function () { id("kr").submit(); }, 0);
      return;
    }
    try { await suites[opts.suite](); }
    catch (e) { rows.push({test:"suite", passed:false, error:String(e)}); }
    fetch("/report" + location.pathname.replace("/echo/", "/case/"), {
      method: "POST", body: JSON.stringify(rows)
    }).then(function (r) {return r.text();}).then(function (next) {
      if (next) location.replace(next);
    });
  });
})();
