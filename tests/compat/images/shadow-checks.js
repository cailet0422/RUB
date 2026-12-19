// These samples use device pixels. A shadow is transformed with the source,
// but its offset and blur are measured in canvas coordinates.
{
  const clear = [0,0,0,0];
  const red = colors[0], green = colors[1];
  const pixel = (ctx,x,y) => Array.from(ctx.getImageData(x,y,1,1).data);

  function shadow(id, draw) {
    const name = "shadow-" + id;
    run(name, async()=>{
      const canvas = document.createElement("canvas");
      canvas.width=160; canvas.height=100;
      const ctx = canvas.getContext("2d");
      ctx.fillStyle=ctx.strokeStyle="#e02040";
      ctx.shadowColor="#20c060";
      ctx.shadowOffsetX=32;
      const sample = (...points) => {
        const actual = points.map(([x,y])=>pixel(ctx,x,y));
        const expected = points.map(([x,y,rgba])=>rgba);
        result(name,actual,expected,actual.every((v,i)=>close(v,expected[i],4)));
      };
      await draw(ctx,sample,name);
    });
  }

  shadow("solid",(ctx,sample)=>{
    ctx.canvas.id="shadow-preview";
    ctx.canvas.width=ctx.canvas.height=80;
    byId("board").appendChild(ctx.canvas);
    // Resizing the canvas resets the state.
    ctx.fillStyle="#e02040";
    ctx.shadowColor="#20c060";
    ctx.shadowOffsetX=40;
    ctx.fillRect(0,0,40,80);
    sample([20,40,red],[60,40,green]);
  });

  shadow("clipped",(ctx,sample)=>{
    ctx.beginPath();
    ctx.rect(20,0,40,40);
    ctx.clip();
    ctx.fillRect(0,0,32,32);
    // The shadow at x=40 comes from a source point outside the final clip.
    sample([10,16,clear],[25,16,red],[40,16,green],[61,16,clear]);
  });

  shadow("offscreen",(ctx,sample)=>{
    ctx.shadowOffsetX=0;
    ctx.shadowOffsetY=32;
    ctx.fillRect(0,-32,32,32);
    sample([16,16,green],[16,36,clear]);
  });

  shadow("transform",(ctx,sample)=>{
    ctx.scale(2,1);
    ctx.shadowOffsetX=24;
    ctx.fillRect(4,4,12,20);
    sample([12,12,red],[44,12,green],[70,12,clear]);
  });

  shadow("alpha",(ctx,sample)=>{
    ctx.fillStyle="rgba(255,0,0,.5)";
    ctx.globalAlpha=.5;
    ctx.shadowColor="rgba(0,0,255,.5)";
    ctx.fillRect(0,0,32,32);
    sample([16,16,[255,0,0,64]],[48,16,[0,0,255,32]]);
  });

  shadow("stroke",(ctx,sample)=>{
    ctx.lineWidth=4;
    ctx.strokeRect(4,4,20,20);
    sample([4,12,red],[36,12,green],[46,12,clear]);
  });

  shadow("repeating-alpha",async(ctx,sample)=>{
    const source=await loaded(new Image(),"/alpha.png");
    ctx.fillStyle=ctx.createPattern(source,"repeat");
    ctx.shadowOffsetY=32;
    ctx.shadowOffsetX=0;
    ctx.shadowColor="blue";
    ctx.fillRect(0,-32,144,32);
    sample([16,16,[0,0,255,128]],[128,16,[0,0,255,128]],[152,16,clear]);
  });

  shadow("path-fill",(ctx,sample)=>{
    ctx.beginPath();
    ctx.moveTo(16,0);
    ctx.lineTo(32,32);
    ctx.lineTo(0,32);
    ctx.closePath();
    ctx.fill();
    sample([16,20,red],[48,20,green],[34,4,clear]);
  });

  shadow("path-stroke",(ctx,sample)=>{
    ctx.lineWidth=8;
    ctx.beginPath();
    ctx.moveTo(12,8);
    ctx.lineTo(12,36);
    ctx.stroke();
    sample([12,20,red],[44,20,green],[44,4,clear]);
  });

  shadow("gradient",(ctx,sample)=>{
    const gradient=ctx.createLinearGradient(0,0,32,0);
    gradient.addColorStop(0,"#e02040");
    gradient.addColorStop(1,"#e02040");
    ctx.fillStyle=gradient;
    ctx.fillRect(0,0,32,32);
    sample([16,16,red],[48,16,green],[72,16,clear]);
  });

  shadow("blurred-transform-image",async(ctx,sample,name)=>{
    const image=await loaded(new Image(),"/alpha.png");
    ctx.translate(8,16);
    ctx.scale(2,2);
    ctx.shadowOffsetX=72;
    ctx.shadowColor="blue";
    ctx.shadowBlur=8;
    ctx.drawImage(image,0,0,24,24);
    const actual = [32,104,79,155].map(x=>pixel(ctx,x,40));
    const expected = [[240,64,32,128],[0,0,255,128],[0,0,255,"0 < alpha < 128"],clear];
    const [src,shadow,edge,far] = actual;
    result(name,actual,expected,close(src,expected[0]) && close(shadow,expected[1]) &&
      close(edge,expected[2].slice(0,3)) && edge[3]>0 && edge[3]<128 && close(far,clear,1));
  });

  // Large or unsupported shadows may be skipped by a constrained renderer.
  // These two checks only assert that the opaque source is still painted.
  shadow("source-large-blur",(ctx,sample)=>{
    ctx.shadowBlur=1000;
    ctx.fillRect(0,0,16,16);
    sample([8,8,red]);
  });

  shadow("source-large-area",(ctx,sample)=>{
    ctx.shadowBlur=4;
    ctx.fillRect(0,0,2048,1024);
    sample([8,8,red],[148,92,red]);
  });

  for (const allow of [true,false]) {
    shadow(allow?"cors":"tainted",async(ctx,sample,name)=>{
      const source=new Image();
      if (allow) source.crossOrigin="anonymous";
      await loaded(source,otherOrigin+(allow?"/allowed.png":"/quad.png"));
      ctx.drawImage(source,0,0,32,32);
      if (allow) {
        sample([8,8,red],[48,16,green]);
      } else {
        let actual="readable";
        try { pixel(ctx,48,16); } catch (e) { actual=e.name; }
        result(name,actual,"SecurityError");
      }
    });
  }
}
