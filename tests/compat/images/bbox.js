// Geometry queries deliberately run on hidden probes, separate from the
// visible pixel board. Each fixture owns its nodes so mutation is isolated.
{
  const make=(contents,attach=true)=>{
    const svg=document.createElementNS("http://www.w3.org/2000/svg","svg");
    svg.setAttribute("viewBox","0 0 240 120");
    svg.innerHTML=contents;
    if (attach) byId("probes").appendChild(svg);
    return svg;
  };
  const box=node=>{
    const rect=node.getBBox();
    return [rect.x,rect.y,rect.width,rect.height];
  };
  const check=(id,fn,expected)=>run("bbox-"+id,async()=>{
    result("bbox-"+id,fn(),expected);
  });
  check("curve",()=>{
    const svg=make('<path transform="scale(3)" d="M0 0 C0 100 100 100 100 0"/>');
    const shape=svg.firstElementChild;
    return [shape.getBBox() instanceof DOMRect,shape.getBBox()!==shape.getBBox(),
            box(shape),box(svg)];
  },[true,true,[0,0,100,75],[0,0,300,225]]);
  check("group",()=>{
    const svg=make('<g transform="translate(3 5)"><ellipse transform="scale(2 3)" cx="10" cy="10" rx="5" ry="2"/></g>');
    return [box(svg.firstElementChild),box(svg)];
  },[[10,24,20,12],[13,29,20,12]]);
  check("root-children",()=>{
    const svg=make('<g><rect width="10" height="20"/></g><rect x="50" y="50" width="50" height="50"/>');
    const g=svg.firstElementChild;
    const out=[box(svg),box(g)];
    svg.lastElementChild.remove();
    out.push(box(svg));
    g.innerHTML='<circle cx="30" cy="70" r="5"/>';
    out.push(box(svg));
    g.remove();
    out.push(box(svg));
    return out;
  },[[0,0,100,100],[0,0,10,20],[0,0,10,20],[25,65,10,10],[0,0,0,0]]);
  check("display",()=>{
    const svg=make('<g><rect width="10" height="20" visibility="hidden"/>'+
      '<rect x="60" y="30" width="20" height="30" display="none"/></g>');
    const g=svg.firstElementChild,excluded=g.lastElementChild;
    const out=[box(g),box(excluded)];
    excluded.removeAttribute("display");
    out.push(box(g));
    excluded.style.display="none";
    out.push(box(g));
    return out;
  },[[0,0,10,20],[60,30,20,30],[0,0,80,60],[0,0,10,20]]);
  check("detached",()=>box(make('<rect x="2" y="4" width="9" height="8"/>',false).firstElementChild),[2,4,9,8]);
  check("use",()=>{
    const svg=make('<defs><rect id="bboxTarget" width="7" height="5"/></defs>'+
      '<use x="10" y="20" href="#bboxTarget"/>');
    return [box(svg.lastElementChild),box(svg)];
  },[[10,20,7,5],[10,20,7,5]]);
  run("bbox-cycle",async()=>{
    const svg=make('<defs><use id="bboxA" href="#bboxB"/><use id="bboxB" href="#bboxA"/></defs>'+
      '<use href="#bboxA"/>');
    const start=performance.now(),values=[];
    for(let n=0;n<32;n++){
      try {values.push(box(svg));}
      catch(error){values.push(error.name);}
    }
    observations.bboxCycle={calls:values.length,milliseconds:performance.now()-start,first:values[0]};
    const bounded=values.every(value=>value==="InvalidStateError"||
      (Array.isArray(value)&&value.length===4&&value.every(v=>v===0)));
    result("bbox-cycle",bounded,true);
    svg.remove();
  });
}
