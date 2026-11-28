(function () {
  const path = document.body.dataset.path;
  let z = 1;
  const zoomer = document.querySelector(".v-zoomer");
  const label = document.querySelector(".v-zoom");
  const setZ = (v) => {
    z = Math.max(0.3, Math.min(3, Math.round(v * 10) / 10));
    if (zoomer) zoomer.style.setProperty("--z", z);
    if (label) label.textContent = Math.round(z * 100) + "%";
  };
  document.querySelectorAll("[data-act]").forEach((b) => {
    b.addEventListener("click", () => {
      switch (b.dataset.act) {
        case "zoom-in": setZ(z + 0.1); break;
        case "zoom-out": setZ(z - 0.1); break;
        case "print": window.print(); break;
        case "external": BRRR.send("open_external", { path }); break;
        case "folder": BRRR.send("show_in_folder", { path }); break;
        case "paper": document.body.classList.toggle("dark-paper"); break;
      }
    });
  });
  document.querySelectorAll(".sheet-tab").forEach((tab) => {
    tab.addEventListener("click", () => {
      document.querySelectorAll(".sheet-tab").forEach((x) => x.classList.toggle("active", x === tab));
      document.querySelectorAll(".sheet").forEach((s) => (s.hidden = s.dataset.sheet !== tab.dataset.sheet));
    });
  });
  document.addEventListener("wheel", (e) => {
    if (e.ctrlKey) { e.preventDefault(); setZ(z + (e.deltaY < 0 ? 0.1 : -0.1)); }
  }, { passive: false });
  BRRR.call("get_state").then((st) => { BRRR.applySettings(st.settings); });
  BRRR.on("settings", (s) => BRRR.applySettings(s));
})();
