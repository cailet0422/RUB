// Dark source pixels must leave the element's paint visible. CSS image
// masks sample alpha, not brightness. White is the underlying page.
{
  byId("board").style.gridTemplateColumns="repeat(8,80px)";
  const url=path=>'url("'+path+'")';
  const icon=(id,image,style="",prefix="mask")=>{
    const node=document.createElement("div");
    node.id="mask-"+id;
    node.style.cssText="background:#e02040;"+prefix+":"+url(image)+" center / 100% 100% no-repeat;"+style;
    byId("board").appendChild(node);
    return node;
  };
  const png=icon("png","/mask.png");
  icon("svg","/mask.svg");
  icon("webkit","/mask.svg","","-webkit-mask");
  const svg='<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 80 80"><path d="M0 0H40V80H0Z"/></svg>';
  const data=icon("data","data:image/svg+xml,"+encodeURIComponent(svg));
  data.style.maskSize="contain";
  const variable=icon("variable","/mask.svg");
  variable.style.setProperty("--icon",url("/mask.png"));
  variable.style.maskImage="var(--icon)";
  icon("partial","/alpha.png");
  icon("position","/mask.png","mask-size:40px 40px;mask-position:right bottom");
  icon("contain","/mask.png","mask-size:contain");
  icon("cover","/mask.png","mask-size:cover;mask-position:left center");
  icon("mirror","/mask.png","transform:scaleX(-1)");
  icon("error","/invalid.png");
  // Diagnostic only. A renderer without SVG resource masks must avoid
  // hiding a whole element by treating a local ID as a failed image URL.
  document.body.insertAdjacentHTML("beforeend",
    '<svg style="position:absolute;width:0;height:0"><defs><mask id="localFull"><rect width="100%" height="100%" fill="white"/></mask></defs></svg>');
  icon("fragment","#localFull");
  icon("oversized","/mask.svg","mask-size:8192px 8192px;mask-position:left top");
  const group=icon("child","/mask.svg");
  group.innerHTML='<div style="position:relative;background:#20c060;width:100%;height:100%"></div>';
  const pseudo=document.createElement("style");
  pseudo.textContent='#mask-pseudo::before{display:block;content:"";width:100%;height:100%;background:#20c060;mask:url(/mask.svg) center/100% 100% no-repeat}';
  document.head.appendChild(pseudo);
  const wrapper=document.createElement("div");
  wrapper.id="mask-pseudo";
  byId("board").appendChild(wrapper);
  // The same opaque image URL is first used as a normal image. A subsequent
  // mask request must still honor anonymous CORS and avoid the URL-only cache.
  run("mask-cors-setup",async()=>{
    const source=await loaded(new Image(),otherOrigin+"/mask.png");
    icon("blocked",otherOrigin+"/mask.png");
    icon("allowed",otherOrigin+"/allowed.mask.png");
    result("mask-cors-setup",source.naturalWidth,64);
  });
  // Reclaiming the RGB bytes for an alpha texture must not affect the
  // normal anonymous image's Canvas pixels at exactly the same URL.
  run("mask-canvas-isolation",async()=>{
    const image=new Image();
    image.crossOrigin="anonymous";
    await loaded(image,"/alpha.png");
    const actual=read(image)[0],expected=[240,64,32,128];
    result("mask-canvas-isolation",actual,expected,close(actual,expected));
  });
  run("mask-style",async()=>{
    const style=getComputedStyle(png);
    result("mask-style",[style.maskImage?.includes("/mask.png"),style.maskRepeat,
      style.maskSize],[true,"no-repeat","100% 100%"]);
  });
}
