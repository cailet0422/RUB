// Keep upstream testharness.js unmodified. Capture these references before
// a page creates global lexical variables such as "const parent = …".
((reportTo, origin) => {
  setup({output:false});
  add_completion_callback((tests, status) => {
    const rows = tests.map(t => [t.name.slice(0,400),t.status,
        t.status === 0 ? "" : String(t.message || "").slice(0,360)]);
    reportTo.postMessage({rubWpt:{
      type:"script",status:status.status,message:String(status.message || "").slice(0,360),
      rows
    }},origin);
  });
})(window.parent, window.location.origin);
