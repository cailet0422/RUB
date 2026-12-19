// A same-document symbol sheet can be an independent SVG root. A
// referenced shape must not also be painted at its definition position.
{
  byId("board").style.gridTemplateColumns="repeat(10,80px)";
  const hidden='style="position:absolute;left:0;top:0;width:0;height:0"';
  document.body.insertAdjacentHTML("beforeend",`
    <svg ${hidden}><defs>
      <rect id="spriteBar" fill="#20c060" width="40" height="80"/>
      <rect id="spriteMutable" fill="#e02040" width="80" height="80"/>
      <symbol id="spriteSymbol" viewBox="0 0 20 20">
        <path fill="#20c060" d="M0 0H20V10H0Z"/>
      </symbol>
      <g id="spriteNested"><use href="#spriteBar" x="40"/></g>
      <g id="spriteCycleA"><use href="#spriteCycleB"/></g>
    </defs></svg>
    <svg ${hidden}><defs>
      <g id="spriteCycleB"><use href="#spriteCycleA"/></g>
    </defs></svg>`);
  byId("board").insertAdjacentHTML("beforeend",`
    <svg id="sprite-rect" viewBox="0 0 80 80"><use href="#spriteBar" x="40"/></svg>
    <svg id="sprite-xlink" viewBox="0 0 80 80"><use xlink:href="#spriteBar"/></svg>
    <svg id="sprite-nested" viewBox="0 0 80 80"><use href="#spriteNested"/></svg>
    <svg id="sprite-symbol" viewBox="0 0 80 80">
      <use href="#spriteSymbol" width="80" height="80"/>
    </svg>
    <svg id="sprite-live" viewBox="0 0 80 80"><use href="#spriteMutable"/></svg>
    <svg id="sprite-cycle" viewBox="0 0 80 80">
      <rect fill="#20c060" width="80" height="80"/>
      <use href="#spriteCycleA"/>
    </svg>`);
  await bound(new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve))));
  byId("spriteMutable").setAttribute("fill","#20c060");
}
