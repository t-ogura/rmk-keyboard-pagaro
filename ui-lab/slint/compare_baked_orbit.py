"""Measure and film the Slint trial in the existing RGB565 firmware host harness."""
from pathlib import Path
from PIL import Image,ImageDraw
import os,sys,shutil,tempfile,subprocess
screen=Path(__file__).resolve().parent
workspace=screen.parents[1]
crate=workspace/"agar-mini-ui-lab"
out=Path(sys.argv[1]).resolve()
out.mkdir(parents=True,exist_ok=True)
study="--ribbons" in sys.argv
labels=["BAKED 11 / 15 FPS","BAKED 22 / 15 FPS","3 PATHS / 8 FPS"] if study else ["11 PATHS","BAKED 11","LIVING RING"]
with tempfile.TemporaryDirectory() as tmp:
    probe=Path(tmp)/"probe"
    shutil.copytree(crate,probe,ignore=shutil.ignore_patterns(".git","target"))
    p=probe/"ui/lab.slint"
    p.write_text(p.read_text().replace("    d := Display {", """    in property <int> trial;
    d := Display { baked-orbit:root.trial==1; full-orbit:root.trial!=2;"""))
    if study:
        p.write_text(p.read_text().replace("baked-orbit:root.trial==1; full-orbit:root.trial!=2;",
            "baked-orbit:root.trial!=2; full-orbit:true; baked-dense:root.trial==1; trio:root.trial==2;"))
    p=probe/"src/lib.rs"
    p.write_text(p.read_text().replace("    pub fn set_motion(", """    pub fn trial(&self, value:i32){self.main.set_trial(value);}
    pub fn set_motion("""))
    p=probe/"examples/measure.rs"
    s=p.read_text().replace("    ui.set_state(state);","    ui.trial(std::env::args().nth(2).unwrap().parse().unwrap());\n    ui.set_state(state);",1)
    s=s[:s.index('    run(&mut ui, &mut buffer, "home, ribbon moving"')]+'''    let mut stats = [(0u64,0f64,0f64,0f64);2];
    for t in 1..=16000 {
        NOW_MS.store(t, Ordering::Relaxed);
        let start=Instant::now();
        if let Some(d)=ui.draw(&mut buffer) {
            let ms=start.elapsed().as_secs_f64()*1000.;
            if t>600 {
                let a=d.width as f64*d.height as f64/PIXELS as f64;
                let row=&mut stats[(a>0.4) as usize];
                row.0+=1; row.1+=ms; row.2=row.2.max(ms); row.3+=a;
            }
        }
        if t <= 4020 && (t==1 || t%67==0 || t%125==0) {save(&dir,&t.to_string(),&buffer);}
    }
    for (group,(n,total,worst,area)) in stats.iter().enumerate() {
        if *n>0 {println!("group {group}: {n} frames, mean {:.3} ms, max {worst:.3} ms, area {:.1}%",total/(*n as f64),area*100./(*n as f64));}
    }
}
'''
    p.write_text(s)
    cargo=Path.home()/".cargo/bin/cargo"
    env=dict(os.environ,AGAR_UI_LAB_SRC=str(screen),CARGO_TARGET_DIR=str(crate/"target"))
    subprocess.run([cargo,"build","--offline","--release","--example","measure"],cwd=probe,env=env,check=True)
    for mode in range(3):
        dest=out/str(mode)
        result=subprocess.check_output([crate/"target/release/examples/measure",dest,str(mode)],text=True)
        (dest/"report.txt").write_text(result)
        print(mode,result,flush=True)
    if "--flash" in sys.argv:
        staged=Path(tmp)/"screen"
        shutil.copytree(screen,staged,ignore=shutil.ignore_patterns("viewer","target"))
        p=staged/"display.slint"
        template=p.read_text()
        env.update(AGAR_UI_LAB_SRC=str(staged),CARGO_TARGET_DIR=os.getenv("AGAR_ARM_TARGET",str(out/"arm-target")),PATH=str(cargo.parent)+":"+env["PATH"])
        for name in (["baked11","baked22","trio"] if study else ["baked"]):
            source=template
            if name!="trio": source=source.replace("baked-orbit: false","baked-orbit: true")
            if name=="baked22": source=source.replace("baked-dense: false","baked-dense: true")
            if name=="trio": source=source.replace("trio: false","trio: true")
            p.write_text(source)
            subprocess.run([cargo,"build","--offline","--release","--features","display-ui-lab"],cwd=workspace/"rmk-keyboard-agar-mini",env=env,check=True)
            elf=Path(env["CARGO_TARGET_DIR"])/"thumbv8m.main-none-eabihf/release/rmk-keyboard-agar-mini"
            (out/f"{name}-size.txt").write_text(subprocess.check_output(["size","-A",elf],text=True))
frames=[]
times=sorted({1,*range(67,4021,67),*range(125,4021,125)})
for t in times:
    canvas=Image.new("RGB",(960,349),"#100c20")
    draw=ImageDraw.Draw(canvas)
    for mode,label in enumerate(labels):
        im=Image.frombytes("RGB",(480,480),(out/str(mode)/f"{t}.rgb").read_bytes())
        canvas.paste(im.resize((320,320),Image.Resampling.LANCZOS),(320*mode,29))
        draw.text((mode*320+12,8),label,fill="white")
    frames.append(canvas)
frames[0].save(out/"baked-comparison.webp",save_all=True,append_images=frames[1:],duration=[b-a for a,b in zip(times,times[1:]+[4087])],loop=0,lossless=True,method=2)

