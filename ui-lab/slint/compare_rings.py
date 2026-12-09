"""Compare the same layer input through the firmware team's RGB565 renderer."""
from pathlib import Path
import os, shutil, subprocess, sys, tempfile
from PIL import Image, ImageDraw

slint = Path(__file__).resolve().parent
workspace = slint.parents[1]
crate = workspace / "agar-mini-ui-lab"
out = Path(sys.argv[1]).resolve()
out.mkdir(exist_ok=True,parents=True)
cargo = str(Path.home()/".cargo/bin/cargo")
env = dict(os.environ)
env["PATH"] = str(Path.home()/".cargo/bin")+os.pathsep+env["PATH"]
with tempfile.TemporaryDirectory() as temp:
    tmp = Path(temp)
    probe = tmp/"probe"
    shutil.copytree(crate,probe,ignore=shutil.ignore_patterns("target",".git"))
    path = probe/"examples/measure.rs"
    source = path.read_text()
    start = source.index('    state.layer = 3;')
    end = source.index('    ui.set_led_effect(4);', start)
    source = source[:start]+'''    state.layer = 3;
    ui.set_state(state);
    for i in 0..14 {
        run(&mut ui, &mut buffer, &format!("transition {i:02}"), 1);
        save(&dir, &format!("step{i:02}"), &buffer);
    }
'''+source[end:]
    path.write_text(source)
    for mode in ("A","B"):
        view = tmp/mode
        shutil.copytree(slint,view,ignore=shutil.ignore_patterns("target","viewer"))
        display=view/"display.slint"
        display.write_text(display.read_text().replace("full-orbit: true","full-orbit: false").replace("living: true","living: false"))
        if mode=="B":
            # Same image binding as the Workbench B button, embedded by the MCU compiler.
            p=view/"display.slint"
            s='import { RingFrames } from "ring-frames.slint";\n'+p.read_text()
            s=s.replace("sequence-mode: false", "sequence-mode: true")
            start=s.index("ribbon-image: ")+len("ribbon-image: ")
            end=s.index(";",start)
            p.write_text(s[:start]+"RingFrames.sequence-image(round(5*sin(ring-progress*180deg)),palette)"+s[end:])
        runenv=dict(env,AGAR_UI_LAB_SRC=str(view),CARGO_TARGET_DIR=str(crate/"target"))
        dest=out/mode
        report=subprocess.check_output([cargo,"run","--offline","--release","--example","measure","--",dest],cwd=probe,env=runenv,text=True)
        (dest/"measure.txt").write_text(report)
        print(mode,report,flush=True)
        if "--flash" in sys.argv:
            fw=workspace/"rmk-keyboard-agar-mini"
            runenv["CARGO_TARGET_DIR"]=str(out/"arm-target")
            subprocess.run([cargo,"build","--release","--offline","--features","display-ui-lab"],cwd=fw,env=runenv,check=True)
            elf=out/"arm-target/thumbv8m.main-none-eabihf/release/rmk-keyboard-agar-mini"
            (dest/"size.txt").write_text(subprocess.check_output(["size","-A",elf],text=True))
frames=[]
for name in ["1_home"]*4+[f"step{i:02}" for i in range(14)]+["step13"]*6:
    canvas=Image.new("RGB",(960,514),"#101021")
    d=ImageDraw.Draw(canvas)
    for x,mode,label in [(0,"A","A    ARC SWEEP"),(480,"B","B    CURVE SEQUENCE")]:
        im=Image.frombytes("RGB",(480,480),(out/mode/(name+".rgb")).read_bytes())
        canvas.paste(im,(x,34))
        d.text((x+16,10),label,fill="white")
    frames.append(canvas)
frames[0].save(out/"compare.webp",save_all=True,append_images=frames[1:],duration=33,loop=0,lossless=True)

