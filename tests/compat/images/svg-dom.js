// Injected into checks() by --svg-dom. Start with visible red/green shapes,
// wait for paint, then update the same elements via live SVG DOM properties.
byId("board").insertAdjacentHTML("beforeend", `
  <svg id="live-use" viewBox="0 0 80 80">
    <defs>
      <rect id="firstSwatch" width="80" height="80" fill="#e02040"/>
      <rect id="secondSwatch" width="80" height="80" fill="#20c060"/>
    </defs>
    <use id="changeHref" href="#firstSwatch"/>
  </svg>
  <svg id="live-offset" viewBox="0 0 80 80">
    <defs>
      <filter id="moveColor" filterUnits="userSpaceOnUse" x="0" y="0" width="80" height="80">
        <feOffset id="changeOffset" dx="0" dy="0"/>
      </filter>
    </defs>
    <rect width="32" height="80" fill="#e02040" filter="url(#moveColor)"/>
  </svg>
  <svg id="live-gradient" viewBox="0 0 80 80">
    <defs><linearGradient id="moveBoundary">
      <stop id="changeStop1" offset="50%" stop-color="#e02040"/>
      <stop id="changeStop2" offset="50%" stop-color="#20c060"/>
    </linearGradient></defs>
    <rect width="80" height="80" fill="url(#moveBoundary)"/>
  </svg>
  <svg id="live-child" viewBox="0 0 80 80">
    <g id="childGroup"><rect width="80" height="80" fill="#e02040"/></g>
  </svg>
  <svg id="live-root" viewBox="0 0 80 80">
    <rect width="80" height="80" fill="#e02040"/>
  </svg>
  <svg id="live-fill" viewBox="0 0 80 80">
    <rect id="changeFill" width="80" height="80" fill="#e02040"/>
  </svg>
  <svg id="live-style" viewBox="0 0 80 80">
    <style id="changeCss">#cssTarget {fill:#e02040}</style>
    <rect id="cssTarget" width="80" height="80"/>
  </svg>`);
const createSvg = name => document.createElementNS("http://www.w3.org/2000/svg",name);
const paint = () => new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve)));
await bound(paint());
for(const id of ["childGroup","live-root"]) {
  const rect=createSvg("rect");
  rect.setAttribute("width","80");
  rect.setAttribute("height","80");
  rect.setAttribute("fill","#20c060");
  byId(id).replaceChildren(rect);
}
byId("changeFill").setAttribute("fill","#20c060");
byId("changeCss").firstChild.data="#cssTarget {fill:#20c060}";
run("svg-live-use", async()=>{
  const target=byId("changeHref");
  const value=target.href;
  const before=value.baseVal;
  value.baseVal="#secondSwatch";
  result("svg-live-use",[value instanceof SVGAnimatedString,value===target.href,before,
    target.getAttribute("href"),value.animVal],[true,true,"#firstSwatch","#secondSwatch","#secondSwatch"]);
});
run("svg-live-offset", async()=>{
  const offset=byId("changeOffset");
  const value=offset.dx;
  const observer=new MutationObserver(()=>{});
  observer.observe(offset,{attributes:true,attributeOldValue:true});
  value.baseVal=40;
  const reflected=offset.getAttribute("dx");
  const changes=observer.takeRecords().map(m=>[m.attributeName,m.oldValue]);
  observer.disconnect();
  result("svg-live-offset",[offset instanceof SVGFEOffsetElement,value instanceof SVGAnimatedNumber,
    value===offset.dx,reflected,value.animVal,changes],
    [true,true,true,"40",40,[["dx","0"]]]);
});
run("svg-live-gradient", async()=>{
  const first=byId("changeStop1").offset;
  const second=byId("changeStop2").offset;
  const initial=first.baseVal;
  first.baseVal=.875;
  second.baseVal=.875;
  result("svg-live-gradient",[initial,first.animVal,second.baseVal],[.5,.875,.875]);
});
run("svg-number-pair", async()=>{
  const el=createSvg("feGaussianBlur");
  const x=el.stdDeviationX, y=el.stdDeviationY;
  el.setAttribute("stdDeviation"," 3, 5 ");
  const values=[x.baseVal,y.animVal];
  x.baseVal=9;
  values.push(x.animVal,y.baseVal);
  el.setAttribute("stdDeviation","4");
  y.baseVal=7;
  values.push(x.baseVal,y.animVal);
  el.setStdDeviation(2,6);
  values.push(x.baseVal,y.animVal);
  el.removeAttribute("stdDeviation");
  values.push(x.baseVal,y.animVal);
  result("svg-number-pair",values,[3,5,9,5,4,7,2,6,0,0]);
});
run("svg-number-invalid", async()=>{
  const el=createSvg("feFuncR");
  const prop=el.slope;
  const values=[el instanceof SVGFEFuncRElement, el instanceof SVGComponentTransferFunctionElement,
    prop.baseVal];
  el.setAttribute("slope","-.25e2");
  values.push(prop.animVal);
  // Engines differ on accepting a lone trailing comma in a scalar value.
  el.setAttribute("slope","2,");
  observations.trailingCommaSlope=prop.baseVal;
  for (const v of ["1px","2,,9","NaN","Infinity","1e999"]) {
    el.setAttribute("slope",v);
    values.push(prop.baseVal);
  }
  try { prop.baseVal=Infinity; } catch(e) { values.push(e.name); }
  result("svg-number-invalid",values,[true,true,1,-25,1,1,1,1,1,"TypeError"]);
});
run("svg-path-length", async()=>{
  const rect=createSvg("rect");
  const prop=rect.pathLength;
  prop.baseVal=25;
  const values=[prop.animVal,rect.getAttribute("pathLength")];
  rect.setAttribute("pathLength","32.5");
  values.push(prop.baseVal);
  rect.removeAttribute("pathLength");
  values.push(prop.baseVal);
  result("svg-path-length",values,[25,"25",32.5,0]);
});
run("svg-xlink-attribute", async()=>{
  const ns="http://www.w3.org/1999/xlink";
  const values=[];
  for (const name of ["a","image","use","linearGradient","radialGradient","pattern"]) {
    const el=createSvg(name);
    const href=el.href;
    el.setAttributeNS(ns,"xlink:href","#before");
    const initial=href.baseVal;
    href.baseVal="#xlink";
    el.setAttribute("href","");
    const blank=href.animVal;
    href.baseVal="#modern";
    const modern=el.getAttribute("href");
    el.removeAttribute("href");
    values.push([initial,el.getAttributeNS(ns,"href"),blank,modern,href.animVal,href===el.href]);
  }
  result("svg-xlink-attribute",values,Array(6).fill(["#before","#xlink","","#modern","#xlink",true]));
});
