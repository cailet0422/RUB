// Injected by --svg-geometry. All values are distances in local user units.
{
  const specimen=document.createElementNS("http://www.w3.org/2000/svg","svg");
  specimen.setAttribute("width","100");
  specimen.setAttribute("height","100");
  byId("probes").appendChild(specimen);
  const shape=(name,attrs)=>{
    const el=document.createElementNS("http://www.w3.org/2000/svg",name);
    for (const [k,v] of Object.entries(attrs)) el.setAttribute(k,v);
    specimen.appendChild(el);
    return el;
  };
  const nearNumbers=(actual,expected)=>actual.length===expected.length &&
    actual.every((n,i)=>Number.isFinite(n) && Math.abs(n-expected[i])<.05);
  const point=(el,distance)=>{
    const p=el.getPointAtLength(distance);
    observations.pointInterface=p.constructor.name;
    return [p.x,p.y];
  };
  const check=(label,expected,measure)=>{
    const id="geometry-"+label;
    run(id,async()=>{
      const actual=measure();
      result(id,actual,expected,nearNumbers(actual,expected));
    });
  };
  const path=d=>shape("path",{d});

  run("geometry-point-type",async()=>{
    const p=path("M0 0L10 10").getPointAtLength(2);
    result("geometry-point-type",[p instanceof DOMPoint,p.z,p.w],[true,0,1]);
  });
  check("line-clamp",[50,10,20,25,40,40,60],()=>{
    const line=shape("line",{x1:10,y1:20,x2:40,y2:60,pathLength:2,transform:"scale(2)"});
    return [line.getTotalLength(),...point(line,-5),...point(line,25),...point(line,1000)];
  });
  check("polyline-polygon",[9,12,3,4],()=>{
    const attrs={points:"0,0 3,4 3,0"};
    const line=shape("polyline",attrs), polygon=shape("polygon",attrs);
    return [line.getTotalLength(),polygon.getTotalLength(),...point(line,5)];
  });
  check("shape-units",[2*(96+48),40+20*Math.PI],()=>{
    const rect=shape("rect",{width:"1in",height:"36pt"});
    const rounded=shape("rect",{width:40,height:20,rx:10});
    return [rect.getTotalLength(),rounded.getTotalLength()];
  });
  check("circle",[20*Math.PI,40,12,30,22],()=>{
    const circle=shape("circle",{cx:30,cy:12,r:10});
    return [circle.getTotalLength(),...point(circle,0),...point(circle,5*Math.PI)];
  });
  check("ellipse",[96.884,10,15],()=>{
    const ellipse=shape("ellipse",{cx:10,cy:5,rx:20,ry:10});
    return [ellipse.getTotalLength(),...point(ellipse,ellipse.getTotalLength()/4)];
  });
  check("percentages",[280,90,30],()=>{
    const root=shape("svg",{width:100,height:50,viewBox:"0 0 200 100"});
    const rect=shape("rect",{x:10,y:20,width:"40%",height:"60%"});
    root.appendChild(rect);
    byId("probes").appendChild(root);
    return [rect.getTotalLength(),...point(rect,90)];
  });
  check("multiple-subpaths",[32,1,2,18,3],()=>{
    const p=path("M1 2l3 4h-3V2z M10 3h20");
    return [p.getTotalLength(),...point(p,0),...point(p,20)];
  });
  check("quadratic-reflection",[59.158,20,0],()=>{
    const p=path("M0 0 q10 20 20 0 t20 0");
    return [p.getTotalLength(),...point(p,p.getTotalLength()/2)];
  });
  check("cubic-reflection",[80,10,15,30,-15],()=>{
    const p=path("M0 0 C0 20 20 20 20 0 S40 -20 40 0");
    return [p.getTotalLength(),...point(p,20),...point(p,60)];
  });
  check("arc",[20*Math.PI,0,10,-10,0],()=>{
    const p=path("M10 0 A10 10 0 1 1 -10 0 a10 10 0 1 1 20 0");
    return [p.getTotalLength(),...point(p,5*Math.PI),...point(p,10*Math.PI)];
  });
  check("malformed-prefix",[50,30,40,25,10,13],()=>{
    const p=path("M0 0L30 40C0 0 0");
    const result=[p.getTotalLength(),...point(p,90)];
    p.setAttribute("d","M0 0h10v15");
    return [...result,p.getTotalLength(),...point(p,23)];
  });
  run("geometry-empty",async()=>{
    const p=path("");
    let message="no error";
    try { point(p,10); } catch (e) { message=e.name; }
    result("geometry-empty",[p.getTotalLength(),message],[0,"InvalidStateError"]);
  });

  // Place two marks sampled along the same visible path. A failed geometry
  // call leaves the red line on screen without the expected green markers.
  const board=shape("svg",{id:"geometry-preview",viewBox:"0 0 80 80"});
  const line=path("M0 20H80");
  line.setAttribute("stroke","#e02040");
  line.setAttribute("stroke-width","10");
  board.appendChild(line);
  byId("board").appendChild(board);
  check("marker-coordinates",[20,20,60,20],()=>{
    const coords=[];
    for (const f of [.25,.75]) {
      const [cx,cy]=point(line,line.getTotalLength()*f);
      coords.push(cx,cy);
      board.appendChild(shape("circle",{cx,cy,r:7,fill:"#20c060"}));
    }
    return coords;
  });
}
