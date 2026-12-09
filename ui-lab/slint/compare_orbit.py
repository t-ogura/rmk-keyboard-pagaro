"""Measure whole-ring motion in the existing host RGB565 renderer and export a comparison."""
from pathlib import Path
import os, shutil, subprocess, sys, tempfile
from PIL import Image, ImageDraw

screen = Path(__file__).resolve().parent
crate = screen.parents[1]/"agar-mini-ui-lab"
out = Path(sys.argv[1]).resolve()
out.mkdir(parents=True, exist_ok=True)
modes = [(22,33),(11,50),(11,67)]
with tempfile.TemporaryDirectory() as tmp:
    probe = Path(tmp)/"probe"
    shutil.copytree(crate,probe,ignore=shutil.ignore_patterns("target",".git"))
    p=probe/"ui/lab.slint"
    s=p.read_text().replace("    d := Display {", """    in property <bool> half;
    in property <int> fps;
    d := Display { full-orbit:true; half-density:root.half; orbit-fps:root.fps;""")
    p.write_text(s)
    p=probe/"src/lib.rs"
    s=p.read_text().replace("    pub fn set_motion(", """    pub fn set_orbit(&self, half:bool, fps:i32) {
        self.main.set_half(half); self.main.set_fps(fps);
    }
    pub fn set_motion(""")
    p.write_text(s)
    p=probe/"examples/measure.rs"
    s=p.read_text().replace("static NOW_MS:", "static STEP: AtomicU64 = AtomicU64::new(33);\nstatic NOW_MS:").replace("NOW_MS.fetch_add(33,", "NOW_MS.fetch_add(STEP.load(Ordering::Relaxed),")
    s=s.replace("    ui.set_state(state);", """    let step:u64=std::env::args().nth(2).unwrap().parse().unwrap();
    STEP.store(step, Ordering::Relaxed);
    ui.set_orbit(std::env::args().nth(3).unwrap()=="11", (1000.0/step as f32).round() as i32);
    ui.set_state(state);""",1)
    s=s[:s.index('    run(&mut ui, &mut buffer, "home, ribbon moving"')]+'''    save(&dir,"0",&buffer);
    for i in 1..=2200/step {
        run(&mut ui, &mut buffer,"sample",1);
        save(&dir,&(i*step).to_string(),&buffer);
    }
    run(&mut ui,&mut buffer,"steady",90);
}
'''
    p.write_text(s)
    env=dict(os.environ,AGAR_UI_LAB_SRC=str(screen),CARGO_TARGET_DIR=str(crate/"target"))
    for count,step in modes:
        dest=out/f"{count}-{step}"
        log=subprocess.check_output([str(Path.home()/".cargo/bin/cargo"),"run","--offline","--release","--example","measure","--",str(dest),str(step),str(count)],cwd=probe,env=env,text=True)
        (dest/"measure.txt").write_text(log)
        print(count,step,log.splitlines()[-1],flush=True)

times=sorted({t for _,step in modes for t in range(0,2200,step)})
frames=[]
for t in times:
    canvas=Image.new("RGB",(990,356),"#100c20")
    label=ImageDraw.Draw(canvas)
    for i,(count,step) in enumerate(modes):
        raw=(out/f"{count}-{step}"/f"{t//step*step}.rgb").read_bytes()
        im=Image.frombytes("RGB",(480,480),raw)
        canvas.paste(im.resize((330,330),Image.Resampling.LANCZOS),(330*i,26))
        label.text((330*i+12,7),f"{count} lines  /  {round(1000/step)} fps",fill="white")
    frames.append(canvas)
frames[0].save(out/"orbit.webp",save_all=True,append_images=frames[1:],duration=[b-a for a,b in zip(times,times[1:]+[2200])],loop=0,lossless=True,method=2)

