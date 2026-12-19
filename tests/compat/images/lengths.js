// Check SVGLength's live object identity separately from geometry queries.
{
  const rect=document.createElementNS("http://www.w3.org/2000/svg","rect");
  const root=document.createElementNS("http://www.w3.org/2000/svg","svg");
  root.setAttribute("width","240");
  root.setAttribute("height","160");
  root.setAttribute("viewBox","0 0 120 80");
  root.appendChild(rect);
  byId("probes").appendChild(root);
  run("length-live",async()=>{
    const width=rect.width,base=width.baseVal,anim=width.animVal;
    const values=[width instanceof SVGAnimatedLength,base instanceof SVGLength,
      width===rect.width,base===rect.width.baseVal,anim===rect.width.animVal,base.value];
    rect.setAttribute("width","60px");
    values.push(base.value,base.valueAsString,anim.value);
    base.value=80;
    values.push(rect.getAttribute("width"),anim.value);
    base.convertToSpecifiedUnits(SVGLength.SVG_LENGTHTYPE_PERCENTAGE);
    values.push(base.unitType,Math.round(base.valueInSpecifiedUnits));
    rect.removeAttribute("width");
    values.push(base.value);
    result("length-live",values,[true,true,true,true,true,0,60,"60px",60,"80px",80,2,67,0]);
  });
  run("length-units",async()=>{
    const length=root.createSVGLength();
    const values=[length.unitType,length.value];
    length.valueAsString="1in";
    values.push(length.value,length.unitType);
    length.convertToSpecifiedUnits(SVGLength.SVG_LENGTHTYPE_PT);
    values.push(length.valueInSpecifiedUnits,length.valueAsString);
    length.newValueSpecifiedUnits(SVGLength.SVG_LENGTHTYPE_PC,2);
    values.push(length.value,length.valueAsString);
    result("length-units",values,[1,0,96,8,72,"72pt",32,"2pc"]);
  });
  run("length-readonly",async()=>{
    const prop=rect.height;
    prop.baseVal.valueAsString="50%";
    const values=[prop.animVal.value];
    const target=prop.animVal;
    for (const f of [()=>{target.value=2},()=>{target.valueAsString="12"},
                     ()=>{target.valueInSpecifiedUnits=6},()=>target.convertToSpecifiedUnits(1),
                     ()=>target.newValueSpecifiedUnits(5,2)]) {
      try { f(); values.push("allowed"); } catch(e) { values.push(e.name); }
    }
    values.push(prop.animVal.value,rect.getAttribute("height"));
    result("length-readonly",values,[40,...Array(5).fill("NoModificationAllowedError"),40,"50%"]);
  });
  run("length-errors",async()=>{
    const length=root.createSVGLength();
    length.value=25;
    const values=[];
    for (const f of [()=>{length.valueAsString="25pxa"},()=>length.newValueSpecifiedUnits(0,4),
                     ()=>length.convertToSpecifiedUnits(99),()=>{length.value=Infinity}]) {
      try { f(); values.push("allowed"); } catch(e) { values.push(e.name); }
    }
    values.push(length.value);
    result("length-errors",values,["SyntaxError","NotSupportedError","NotSupportedError","TypeError",25]);
  });
  const board=document.createElementNS("http://www.w3.org/2000/svg","svg");
  board.id="length-preview";
  board.setAttribute("viewBox","0 0 80 80");
  board.innerHTML='<rect width="80" height="80" fill="#e02040"/><rect width="80" height="80" fill="#20c060"/>';
  byId("board").appendChild(board);
  run("length-paint",async()=>{
    await new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve)));
    const target=board.lastChild;
    target.width.baseVal.valueAsString="50%";
    target.x.baseVal.value=40;
    result("length-paint",[target.width.baseVal.value,target.x.baseVal.value],[40,40]);
  });
}
