// Test three separate paths. Direct CSS gradients do not use an image URL.
{
  byId("board").style.gridTemplateColumns="repeat(8,80px)";
  for (const kind of ["linear","radial"]) {
    const linear = kind==="linear";
    const def=linear?'linearGradient':'radialGradient';
    const paint=kind+"-paint",mask=kind+"-internal";
    const stops='<stop offset="20%" stop-color="white"/><stop offset="80%" stop-color="white" stop-opacity="0"/>';
    const gradient='<'+def+' id="'+paint+'">'+stops+'</'+def+'>';
    const square='<rect width="80" height="80" fill="url(#'+paint+')"/>';
    const svg='<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 80 80">';
    const image=svg+'<defs>'+gradient+'</defs>'+square+'</svg>';
    const inline='<svg id="gradient-inline-'+kind+'" viewBox="0 0 80 80"><defs>'+gradient+
      '<mask id="'+mask+'">'+square+'</mask></defs>'+
      '<rect width="80" height="80" fill="#e02040" mask="url(#'+mask+')"/></svg>';
    byId("board").insertAdjacentHTML("beforeend",inline);
    for (const source of ["url","css"]) {
      const box=document.createElement("div");
      box.id="gradient-"+source+"-"+kind;
      const functionName=linear?"linear-gradient(to right":"radial-gradient(circle 40px at center";
      const maskImage=source==="url"?'url("data:image/svg+xml,'+encodeURIComponent(image)+'")':
        functionName+",black 20%,transparent 80%)";
      box.style.cssText="background:#e02040;mask-image:"+maskImage+";mask-size:100% 100%;mask-repeat:no-repeat";
      byId("board").appendChild(box);
    }
  }
}
{
  byId("board").style.gridTemplateColumns="repeat(10,80px)";
  for(const [name,gradient] of [
    ["reverse","linear-gradient(to left, black 40%, transparent 60%)"],
    ["vertical","linear-gradient(to bottom, black 50%, transparent 50%)"],
    ["repeat","repeating-linear-gradient(to right,black 0px 20px,transparent 20px 40px)"],
    ["diagonal","linear-gradient(to bottom right,black 30%,transparent 70%)"],
    ["ellipse","radial-gradient(ellipse 40px 16px at 25% 50%,black 40%,transparent 60%)"],
    ["oversized","linear-gradient(to right,black 20%,transparent 80%)"]
  ]) {
    const box=document.createElement("div");
    box.id="gradient-"+name;
    const size=name==="oversized"?"8192px 8192px":"100% 100%";
    box.style.cssText="background:#e02040;mask-image:"+gradient+";mask-size:"+size+
      ";mask-position:left top;mask-repeat:no-repeat";
    byId("board").appendChild(box);
  }
}
