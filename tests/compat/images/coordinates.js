// Use screen coordinates in CSS pixels. An unchanged bounding box on a
// hidden root is insufficient to pass the nested local transform checks.
{
  const make=(viewBox,body)=>{
    const svg=document.createElementNS("http://www.w3.org/2000/svg","svg");
    svg.style.cssText="position:absolute;left:300px;top:120px;visibility:hidden";
    svg.setAttribute("width","200");
    svg.setAttribute("height","120");
    svg.setAttribute("viewBox",viewBox);
    svg.innerHTML=body;
    document.body.appendChild(svg);
    return svg;
  };
  const parts=m=>[m.a,m.b,m.c,m.d,m.e,m.f].map(x=>Math.round(x*1000)/1000);
  const check=(id,f,expected)=>run("ctm-"+id,async()=>result("ctm-"+id,f(),expected));
  check("factories",()=>{
    const root=make("0 0 100 60","");
    const m=root.createSVGMatrix(),p=root.createSVGPoint(),r=root.createSVGRect();
    p.x=3;p.y=4;
    const mapped=p.matrixTransform(m.translate(7,8).scale(2));
    return [parts(m),mapped.x,mapped.y,r.x,r.y,r.width,r.height,m!==root.createSVGMatrix()];
  },[[1,0,0,1,0,0],13,16,0,0,0,0,true]);
  check("lookup",()=>{
    const root=make("0 0 100 60",'<g><rect id="ctmLocalId"/></g>');
    const node=root.firstElementChild.firstElementChild;
    return [root.getElementById("ctmLocalId")===node,root.getElementById("board")===null,
      root.getElementById("")===null,node.ownerSVGElement===root,node.viewportElement===root,
      root.ownerSVGElement===null];
  },[true,true,true,true,true,true]);
  check("transform",()=>{
    const svg=make("10 20 100 60",'<g transform="translate(5,6)"><rect transform="scale(2,3)"/></g>');
    const node=svg.firstElementChild.firstElementChild;
    const before=parts(node.getCTM());
    node.setAttribute("transform","rotate(90)");
    return [before,parts(node.getCTM()),parts(svg.getCTM())];
  },[[4,0,0,6,-10,-28],[0,2,-2,0,-10,-28],[2,0,0,2,-20,-40]]);
  check("screen",()=>{
    const svg=make("10 20 100 60",'<g transform="translate(5,6)"><rect transform="scale(2,3)"/></g>');
    const node=svg.firstElementChild.firstElementChild;
    const screen=node.getScreenCTM();
    const point=svg.createSVGPoint();
    point.x=310;point.y=122;
    const local=point.matrixTransform(screen.inverse());
    return [parts(screen),Math.round(local.x*1000)/1000,Math.round(local.y*1000)/1000];
  },[[4,0,0,6,290,92],5,5]);
  check("fit",()=>{
    const svg=make("0 0 40 40","");
    const out=[parts(svg.getCTM())];
    svg.setAttribute("preserveAspectRatio","xMaxYMin meet");
    out.push(parts(svg.getCTM()));
    svg.setAttribute("preserveAspectRatio","none");
    out.push(parts(svg.getCTM()));
    svg.setAttribute("preserveAspectRatio","xMidYMax slice");
    out.push(parts(svg.getCTM()));
    return out;
  },[[3,0,0,3,40,0],[3,0,0,3,80,0],[5,0,0,3,0,0],[5,0,0,5,0,-80]]);
  check("nested",()=>{
    const svg=make("0 0 100 60",'<svg x="10" y="5" width="60" height="40" viewBox="0 0 30 20">'+
      '<rect x="1" y="2" width="5" height="8" transform="translate(3 4)"/></svg>');
    const nested=svg.firstElementChild,node=nested.firstElementChild;
    const box=svg.getBBox();
    return [parts(node.getCTM()),parts(node.getScreenCTM()),[box.x,box.y,box.width,box.height]];
  },[[2,0,0,2,16,13],[4,0,0,4,332,146],[18,17,10,16]]);
  byId("board").insertAdjacentHTML("beforeend",`
    <svg id="ctm-preview" viewBox="0 0 40 40">
      <g transform="translate(20 0)"><rect width="20" height="40" fill="#20c060"/></g>
    </svg>`);
  check("preview",()=>{
    const svg=byId("ctm-preview");
    const p=svg.createSVGPoint();
    p.x=60;p.y=40;
    const local=p.matrixTransform(svg.firstElementChild.getCTM().inverse());
    return [local.x,local.y];
  },[10,20]);
}
