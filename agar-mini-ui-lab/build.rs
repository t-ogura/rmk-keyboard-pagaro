use std::path::{Path, PathBuf};

/// Copy the screen's sources into OUT_DIR, applying the one change below.
/// The originals in ../ui-lab/slint are never written to.
fn staged_copy(source: &Path, staged: &Path) {
    let _ = std::fs::remove_dir_all(staged);
    std::fs::create_dir_all(staged.join("assets")).unwrap();
    for entry in std::fs::read_dir(source).unwrap().flatten() {
        let path = entry.path();
        println!("cargo:rerun-if-changed={}", path.display());
        if path.extension().is_some_and(|e| e == "slint") {
            let text = std::fs::read_to_string(&path).unwrap();
            let mut text = work_around_checkbox(&text);
            if std::env::var_os("CARGO_FEATURE_WIDE_TOUCH").is_some() {
                text = wide_touch(&entry.file_name().to_string_lossy(), &text);
            }
            if entry.file_name() == "display.slint" {
                text = expose(&text);
                let bake = std::env::var_os("CARGO_FEATURE_OWN_BACKDROP").is_some();
                let (display, backdrop) = split_backdrop(&text, bake);
                text = display;
                std::fs::write(staged.join("backdrop.slint"), backdrop).unwrap();
            }
            if entry.file_name() == "display.slint" {
                std::fs::write(staged.join("sheet_ground.slint"), sheet_ground(&text)).unwrap();
                let quick = std::env::var_os("CARGO_FEATURE_QUICK_SHEET").is_some();
                text = quick_sheet(&text, quick);
                text = sheet_strip(&text, quick && std::env::var_os("CARGO_FEATURE_OWN_STRIP").is_some());
            }
            if std::env::var_os("CARGO_FEATURE_OWN_STRIP").is_some() && entry.file_name() == "display.slint" {
                text = without_home_strip(&text);
            }
            if std::env::var_os("CARGO_FEATURE_STEADY_LAYER").is_some() && entry.file_name() == "display.slint" {
                text = steady_layer(&text);
            }
            if std::env::var_os("CARGO_FEATURE_OWN_RIBBON").is_some() && entry.file_name() == "display.slint" {
                text = without_slint_ribbon(&text);
            }
            std::fs::write(staged.join(entry.file_name()), text).unwrap();
        }
    }
    for entry in std::fs::read_dir(source.join("assets")).unwrap().flatten() {
        println!("cargo:rerun-if-changed={}", entry.path().display());
        std::fs::copy(entry.path(), staged.join("assets").join(entry.file_name())).unwrap();
    }
}

/// WORKAROUND (Slint 1.19.0): a std-widgets `CheckBox` without `font-size`
/// makes the glyph embedding for the software renderer panic ("large glyph y
/// coordinate") in the fluent, cosmic and cupertino styles. Giving it a size
/// avoids it. Remove once display.slint sets a font-size on its CheckBox.
fn work_around_checkbox(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 32);
    let mut rest = text;
    while let Some(at) = rest.find("CheckBox {") {
        let (before, after) = rest.split_at(at + "CheckBox {".len());
        out.push_str(before);
        let body_end = after.find('}').unwrap_or(after.len());
        if !after[..body_end].contains("font-size") {
            out.push_str("font-size:14px;");
        }
        rest = after;
    }
    out.push_str(rest);
    out
}

/// ui/lab.slint reads the palette's three colours and the drag offset, which
/// the screen declares `private`, and the position of the sheet, which has no
/// property at all. In the copy the former become `out` and `sheet-top` is
/// added. Remove once display.slint declares them `out` itself.
fn expose(text: &str) -> String {
    let mut text = text.to_string();
    for (kind, name) in [
        ("color", "primary-light"),
        ("color", "middle-light"),
        ("color", "edge-light"),
        ("float", "yaw"),
        ("float", "pitch"),
        ("float", "phase"),
        // For `sheet-plain` and `sheet-pulled` of ui/lab.slint.
        ("int", "zone"),
        ("bool", "picking-effect"),
        ("length", "sheet-drag"),
        // For `layer-moving` of ui/lab.slint.
        ("float", "progress"),
    ] {
        let private = format!("private property <{kind}> {name}");
        if text.contains(&private) {
            text = text.replace(&private, &format!("out property <{kind}> {name}"));
        } else if !text.contains(&format!("out property <{kind}> {name}")) {
            println!("cargo:warning=display.slint has no `{private}`: ui/lab.slint will not find `{name}`");
        }
    }
    // ui/lab.slint puts the LED strip into a window of its own (own-strip).
    if text.contains("\ncomponent LedStrip inherits") {
        text = text.replace("\ncomponent LedStrip inherits", "\nexport component LedStrip inherits");
    } else if !text.contains("export component LedStrip inherits") {
        println!("cargo:warning=display.slint has no `component LedStrip`: ui/lab.slint will not find it");
    }
    // Where the sheet is while it slides: `out property <length> sheet-top`.
    if !text.contains("property <length> sheet-top") {
        match text.lines().find(|line| line.trim_start().starts_with("sheet := Rectangle {")) {
            Some(line) => {
                let indent = &line[..line.len() - line.trim_start().len()];
                let with = format!("{indent}out property <length> sheet-top: sheet.y;\n{line}");
                text = text.replacen(line, &with, 1);
            }
            None => println!("cargo:warning=display.slint has no `sheet := Rectangle {{`: ui/lab.slint will not find `sheet-top`"),
        }
    }
    text
}

/// own-ribbon: the ribbon is drawn by src/ribbon.rs, so the screen's own
/// `Afterglow` must never be created. Its condition is replaced by `false`.
fn without_slint_ribbon(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut found = false;
    for line in text.lines() {
        // Every ribbon the screen can show in its full-orbit mode: the paths
        // and the pre-drawn frames (BakedOrbit, BakedOrbit22).
        let ribbon = [": Afterglow {", ": BakedOrbit {", ": BakedOrbit22 {"].iter().find_map(|name| line.find(name));
        match ribbon {
            Some(colon) if line.trim_start().starts_with("if ") => {
                let indent = &line[..line.len() - line.trim_start().len()];
                out.push_str(indent);
                out.push_str("if false");
                out.push_str(&line[colon..]);
                found = true;
            }
            _ => out.push_str(line),
        }
        out.push('\n');
    }
    if !found {
        println!("cargo:warning=own-ribbon: no `if ...: Afterglow {{` in display.slint; the screen may draw its own ribbon too");
    }
    without_ring_glints(&out)
}

/// own-ribbon: `RingGlints` is taken out as well. In the full-orbit mode,
/// the only one this build has, it shows nothing (its `sector` is -1 and
/// every image in it is conditional on a sector), but it is 480 x 360 and
/// its place follows `yaw` and `pitch`: every step of the ribbon swinging
/// back after the trackball or a drag made the screen redraw that whole area
/// (290 ms a frame on the RP2350, for some 30 s; seen 2026-12-06).
fn without_ring_glints(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 16);
    let mut found = false;
    for line in text.lines() {
        if line.trim_start().starts_with("RingGlints {") {
            let indent = &line[..line.len() - line.trim_start().len()];
            out.push_str(indent);
            out.push_str("if false: ");
            out.push_str(line.trim_start());
            found = true;
        } else {
            out.push_str(line);
        }
        out.push('\n');
    }
    if !found {
        println!("cargo:warning=own-ribbon: no `RingGlints {{` in display.slint; if something else follows `yaw` and `pitch`, the screen is redrawn whenever the ribbon swings");
    }
    out
}

/// The screen's ground: its background (dark, or a pale theme's gradient) and
/// the two soft lights on it, the first things `Display` draws. They are
/// copied, as they are written, into a component of their own (`Backdrop` in
/// the generated backdrop.slint, used by `BackdropWindow` of ui/lab.slint);
/// `Display` gets a property `use-backdrop`.
///
/// `bake` (own-backdrop): in `Display` they are drawn only while
/// `use-backdrop` is off; while it is on, `Display` draws no ground at all
/// and the library puts a picture of it under what is drawn. The library
/// draws that picture with `BackdropWindow` and switches
/// (`Ui::update_backdrop`). The lights are a small image stretched over most
/// of the screen and blended, twice; redrawing anything in front of them
/// means blending them again (two thirds of a layer change's drawing time).
fn split_backdrop(text: &str, bake: bool) -> (String, String) {
    const FIRST: &str = "if !root.pale: Rectangle {x:0;y:0;width:480px;height:480px;";
    const LAST: &str = "opacity:root.pale || root.effect==4 ? 0 : root.brightness*";
    /// What the copied lines may refer to, with the types `Backdrop` declares.
    const INPUTS: [(&str, &str); 10] = [
        ("bool", "pale"),
        ("color", "ground-a"),
        ("color", "ground-b"),
        ("color", "ground-c"),
        ("bool", "rainbowish"),
        ("color", "primary-light"),
        ("color", "edge-light"),
        ("color", "live-tint"),
        ("int", "effect"),
        ("float", "brightness"),
    ];
    let lines: Vec<&str> = text.lines().collect();
    let first = lines.iter().position(|line| line.trim_start().starts_with(FIRST));
    let last = lines.iter().rposition(|line| line.trim_start().starts_with(LAST));
    let found = match (first, last) {
        (Some(first), Some(last)) if first < last && last - first < 16 => {
            // Everything they refer to must be something `Backdrop` is given.
            let ground = lines[first..=last].join("\n");
            let unknown = ground.split("root.").skip(1).find_map(|rest| {
                let name: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '-').collect();
                (!INPUTS.iter().any(|(_, known)| *known == name)).then_some(name)
            });
            match unknown {
                None => Some((first, last, ground)),
                Some(name) => {
                    println!("cargo:warning=display.slint: the ground refers to `root.{name}`, which build.rs does not know");
                    None
                }
            }
        }
        _ => {
            println!("cargo:warning=display.slint: the ground (background and the two lights) was not found where build.rs expects it");
            None
        }
    };
    let mut backdrop = String::from("// Generated by build.rs from display.slint: the screen's ground by itself.\nexport component Backdrop inherits Rectangle {\n    width: 480px; height: 480px;\n");
    for (kind, name) in INPUTS {
        backdrop.push_str(&format!("    in property <{kind}> {name};\n"));
    }
    if let Some((_, _, ground)) = &found {
        backdrop.push_str(ground);
        backdrop.push('\n');
    }
    backdrop.push_str("}\n");

    // `Display` always has the switch; it does something only when baking.
    let mut display = String::with_capacity(text.len() + 256);
    for (index, line) in lines.iter().enumerate() {
        match &found {
            Some((first, last, _)) if bake && (*first..=*last).contains(&index) => {
                // Each element of the ground only while the picture is not shown.
                let indent = &line[..line.len() - line.trim_start().len()];
                let element = line.trim_start();
                display.push_str(indent);
                if let Some(condition) = element.strip_prefix("if ") {
                    display.push_str("if !root.use-backdrop && ");
                    display.push_str(condition);
                } else if element.starts_with("Image {") {
                    display.push_str("if !root.use-backdrop: ");
                    display.push_str(element);
                } else {
                    display.push_str(element);
                }
                display.push('\n');
            }
            _ => {
                display.push_str(line);
                display.push('\n');
            }
        }
        if line.starts_with("export component Display inherits") {
            display.push_str("    in property <bool> use-backdrop;\n");
        }
    }
    if bake && found.is_none() {
        panic!("own-backdrop: display.slint's ground was not recognised (see the warning above); build.rs `split_backdrop` has to be adapted to it");
    }
    (display, backdrop)
}

/// The line of display.slint that gives a sheet its ground.
const SHEET_STYLE: &str = "background:@linear-gradient(145deg,#fffaff 0%,#f5effb 55%,#eae2f5 100%);border-radius:28px;border-width:1px;border-color:white;";

/// The colour of the veil behind a sheet, as display.slint has it (the line
/// `VEIL` in `quick_sheet` holds it too, and is looked for).
const VEIL_COLOUR: &str = "#33213c30";

/// The generated sheet_ground.slint: the veil over the whole screen and a
/// sheet's ground on it, where a sheet is (8, 93; 464 x 379), for
/// `SheetWindow` of ui/lab.slint. Always generated; used with quick-sheet.
fn sheet_ground(text: &str) -> String {
    let found = text.lines().any(|line| line.trim() == SHEET_STYLE);
    if !found {
        println!("cargo:warning=display.slint has no `{SHEET_STYLE}`: the picture of a sheet's ground would be wrong (quick-sheet refuses to build then)");
    }
    format!(
        "// Generated by build.rs from display.slint: the veil and a sheet's own ground.\nexport component SheetScene inherits Rectangle {{\n    width: 480px; height: 480px;\n    Rectangle {{x:0;y:0;width:480px;height:480px;background:{VEIL_COLOUR};}}\n    Rectangle {{x:8px;y:93px;width:464px;height:379px;{SHEET_STYLE}}}\n}}\n"
    )
}

/// quick-sheet: a sheet is in its place at once, and what it hides is not
/// drawn. `Display` gets a property `sheet-covers` either way (ui/lab.slint
/// reads it); without the feature it is never true and nothing else changes.
///
/// The slide: the screen lets a sheet slide in and out in 360 ms. On the
/// RP2350 one frame with a sheet in it takes longer than that, so the slide
/// showed as one or two more slow frames and nothing else (measured
/// 2026-12-07: 344 + 505 + 475 ms to open one). It is taken out.
///
/// The pull: the screen lets a sheet follow the finger that pulls its head
/// down, and closes it if it is let go more than 70 px down. Following
/// meant a whole frame with the sheet in it (0.4 to 0.5 s) for every move
/// of the finger, during which the touch panel is not read: a slow pull
/// came out as single pictures, and a quick one was over before the
/// second read, so the sheet stayed (the user, 2026-12-07: "とっさにさっと
/// 行った動作では全然反応してくれない"). The sheet now stays where it is
/// while it is pulled; only the small bar at its head grows and darkens
/// once the pull is far enough to close it. Letting go works as before.
///
/// The sheet's own ground: a gradient over 464 x 379 pixels, which was 40 %
/// of the frame in which a sheet opens (measured 2026-12-07, bench d0: 91
/// of 229 samples in `draw_linear_ramp`). While the screen draws its
/// ground itself (`!use-backdrop`) the sheet draws it as it always did.
/// Otherwise it is not drawn by the screen at all: the library has a
/// picture of the screen's ground with the veil and a sheet's ground on
/// it (`SheetWindow` of ui/lab.slint, from the generated
/// sheet_ground.slint; `Ui::render` makes it when a sheet first opens on
/// a ground) and copies the sheet's box from it under what is redrawn
/// (`Grounded`, `sheet_span` in src/lib.rs). The round corners are in
/// that picture as the screen would draw them, veil behind them and all.
/// (Two earlier forms let the screen draw parts of the sheet's ground
/// through clips; a gradient drawn through a clip comes out one step of
/// green off in a pixel here and there, as examples/sheet_check.rs showed.)
///
/// What is hidden: the renderer draws every item of the region it redraws,
/// also those behind something solid. While a sheet is open
/// (`sheet-covers`) it is at
/// 8,93 .. 472,472 with corners of 28 px, so
/// - the home screen from "CURRENT LAYER" down to the lock tags lies wholly
///   behind it and is made invisible (it stays alive: layer, tags and cards
///   are up to date when the sheet goes);
/// - the veil behind the sheet is cut up. With the picture: the four
///   strips round the sheet's box, 8,93 .. 472,472 (`sheet_span` in
///   src/lib.rs repeats it; the veil inside the box is in the picture).
///   Without it: those and the box's four corners of 28 x 28 pixels,
///   which is everything the sheet does not cover solidly.
/// examples/sheet_check.rs compares the frames with those of the screen as
/// it is: they must be equal wherever a sheet is at rest (not while it
/// slides or is pulled, where the two differ on purpose).
fn quick_sheet(text: &str, quick: bool) -> String {
    const SLIDE: &str = "animate y {duration:root.motion && !root.sheet-dragging ? 360ms : 0ms;easing:ease-out;}";
    const HIDDEN_FROM: &str = "Text {x:0;y:138px;width:480px;horizontal-alignment:center;text:\"C U R R E N T   L A Y E R\"";
    const VEIL: &str = "if root.panel!=0: Rectangle {x:0;y:0;width:480px;height:480px;background:#33213c30; TouchArea {clicked=>{root.panel=0;}}}";
    const SHEET: &str = "sheet := Rectangle {";
    const SHEET_PLACE: &str = "x:8px;y:root.panel==0 ? 490px : 93px + root.sheet-drag;width:464px;height:379px;";
    const BAR: &str = "Rectangle {x:214px;y:10px;width:36px;height:3px;border-radius:2px;background:#cbb7de;}";
    let mut style = false;
    const LED_SHEET_STRIP: &str = "LedStrip {x:0;y:84px;width:424px;height:20px;";
    let mut strip = false;
    let mut out = String::with_capacity(text.len() + 1024);
    let (mut slide, mut hidden, mut veil, mut sheet, mut place, mut bar) = (false, false, false, false, false, false);
    for line in text.lines() {
        let trimmed = line.trim();
        let indent = &line[..line.len() - line.trim_start().len()];
        if trimmed.starts_with(SHEET) && !sheet {
            sheet = true;
            let covers = if quick { "root.panel!=0" } else { "false" };
            out.push_str(&format!("{indent}out property <bool> sheet-covers: {covers};\n"));
        }
        if !quick {
            out.push_str(line);
            out.push('\n');
            continue;
        }
        if trimmed == SHEET_PLACE {
            place = true;
            out.push_str(&format!("{indent}x:8px;y:root.panel==0 ? 490px : 93px;width:464px;height:379px;\n"));
            continue;
        }
        // The LED sheet's strip follows the lights' phase, which runs on the
        // home screen as well. The sheet's contents stay alive below the
        // screen while it is closed, so after one visit to the LED sheet the
        // strip asked for a redraw every 33 ms for good: nothing came of it
        // (it is not on the screen), but the renderer walked the screen each
        // time, and the home screen ran at 8 to 10 frames a second instead of
        // 15 until another sheet was opened (measured 2026-12-07). Its phase
        // now stands still unless the LED sheet is open.
        if trimmed.starts_with(LED_SHEET_STRIP) && trimmed.contains("phase:root.phase;") && !strip {
            strip = true;
            out.push_str(indent);
            out.push_str(&trimmed.replacen("phase:root.phase;", "phase:root.panel==3 ? root.phase : 0;", 1));
            out.push('\n');
            continue;
        }
        if trimmed == SHEET_STYLE {
            style = true;
            out.push_str(&format!("{indent}if !root.use-backdrop: Rectangle {{x:0;y:0;width:464px;height:379px;{SHEET_STYLE}}}\n"));
            continue;
        }
        if trimmed == BAR {
            bar = true;
            out.push_str(&format!("{indent}Rectangle {{\n"));
            out.push_str(&format!("{indent}    private property <bool> far: root.sheet-drag>root.sheet-close-at;\n"));
            out.push_str(&format!("{indent}    x:self.far ? 196px : 214px;y:10px;width:self.far ? 72px : 36px;height:self.far ? 5px : 3px;\n"));
            out.push_str(&format!("{indent}    border-radius:2px;background:self.far ? #432b5c : #cbb7de;\n"));
            out.push_str(&format!("{indent}}}\n"));
            continue;
        }
        if trimmed == SLIDE {
            slide = true;
            continue;
        }
        if trimmed.starts_with(HIDDEN_FROM) && !hidden {
            hidden = true;
            out.push_str(&format!("{indent}Rectangle {{x:0;y:0;width:480px;height:480px;visible:!root.sheet-covers;\n"));
        }
        if trimmed == VEIL && hidden && !veil {
            veil = true;
            out.push_str(&format!("{indent}}}\n"));
            out.push_str(&format!("{indent}if root.sheet-covers: Rectangle {{x:0;y:0;width:480px;height:480px;\n"));
            out.push_str(&format!("{indent}    TouchArea {{clicked=>{{root.panel=0;}}}}\n"));
            // Round the sheet's box (8,93 .. 472,472) ...
            for (x, y, width, height) in [(0, 0, 480, 93), (0, 93, 8, 379), (472, 93, 8, 379), (0, 472, 480, 8)] {
                out.push_str(&format!("{indent}    Rectangle {{x:{x}px;y:{y}px;width:{width}px;height:{height}px;background:{VEIL_COLOUR};}}\n"));
            }
            // ... and, while the sheet draws its ground itself, its four corners.
            for (x, y) in [(8, 93), (444, 93), (8, 444), (444, 444)] {
                out.push_str(&format!("{indent}    if !root.use-backdrop: Rectangle {{x:{x}px;y:{y}px;width:28px;height:28px;background:{VEIL_COLOUR};}}\n"));
            }
            out.push_str(&format!("{indent}}}\n"));
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    if !sheet {
        println!("cargo:warning=display.slint has no `{SHEET}`: ui/lab.slint will not find `sheet-covers`");
    }
    if quick && !strip {
        println!("cargo:warning=quick-sheet: no `{LED_SHEET_STRIP}` with `phase:root.phase;` in display.slint; if the LED sheet has something that moves, it goes on asking for redraws while the sheet is closed");
    }
    if quick && !(slide && hidden && veil && place && bar && style) {
        // Half of it would show a screen with parts missing or drawn twice.
        panic!("quick-sheet: display.slint is not as build.rs `quick_sheet` expects it (slide {slide}, home {hidden}, veil {veil}, sheet's place {place}, bar {bar}, sheet's ground {style}); adapt it, and `sheet_span` in src/lib.rs");
    }
    out
}

/// wide-touch: a button answers a finger that comes down a little outside it.
/// Nothing is drawn differently: only the `TouchArea`s grow, into the room
/// round the button. (Slint hands a touch to an item's children also where
/// the touch is outside the item, so a `TouchArea` may be larger than what
/// it belongs to; examples/reach_check.rs tries it.)
///
/// How far: never as far as the next button's face. Where two reaches meet
/// in the gap between two buttons, the one drawn later gets the touch.
/// - `Chip` (controls.slint): 4 px to the sides, 6 px up and down, the
///   narrowest gaps there are between chips (4 px) and between a chip and a
///   slider above or below it (6 px). Set per chip with `reach-x`, `reach-y`.
/// - the sheet's close button has room round it: 8 px to the sides, 16 px up
///   and down (44 x 44 becomes 60 x 76).
/// - the three zone chips of the LED sheet, the lowest there are (34 px):
///   10 px up and down.
/// - the cards of the home screen: 4 px to the sides (they are 8 px apart),
///   8 px up and down.
/// - the five colours of the LED sheet (6 px apart): 3 px to the sides, 6 px
///   up and down.
/// Sliders and toggles are left as they are: their areas are already larger
/// than what is drawn.
fn wide_touch(file: &str, text: &str) -> String {
    // (file, what is there, what it becomes)
    let changes: [(&str, &str, &str); 6] = [
        (
            "controls.slint",
            "    in property <length> text-size: 15px;\n",
            "    in property <length> text-size: 15px;\n    in property <length> reach-x: 4px;\n    in property <length> reach-y: 6px;\n",
        ),
        (
            "controls.slint",
            "    hit := TouchArea { clicked => { root.tapped(); } }",
            "    hit := TouchArea { x: -root.reach-x; y: -root.reach-y; width: root.width + 2 * root.reach-x; height: root.height + 2 * root.reach-y; clicked => { root.tapped(); } }",
        ),
        (
            "display.slint",
            "    hit := TouchArea { clicked => { root.tapped(); } }",
            "    hit := TouchArea { x: -4px; y: -8px; width: root.width + 8px; height: root.height + 16px; clicked => { root.tapped(); } }",
        ),
        (
            "display.slint",
            "Chip {x:396px;y:20px;width:44px;height:44px;border-radius:22px;text:\"×\";",
            "Chip {x:396px;y:20px;width:44px;height:44px;border-radius:22px;reach-x:8px;reach-y:16px;text:\"×\";",
        ),
        (
            "display.slint",
            "Chip {x:186px+i*62px;y:26px;width:58px;height:34px;",
            "Chip {x:186px+i*62px;y:26px;width:58px;height:34px;reach-y:10px;",
        ),
        (
            "display.slint",
            "TouchArea {clicked=>{root.set-tint(col);root.set-tint-from(0);}}",
            "TouchArea {x:-3px;y:-6px;width:parent.width+6px;height:parent.height+12px;clicked=>{root.set-tint(col);root.set-tint-from(0);}}",
        ),
    ];
    let mut text = text.to_string();
    for (in_file, old, new) in changes {
        if in_file != file {
            continue;
        }
        if text.matches(old).count() == 1 {
            text = text.replacen(old, new, 1);
        } else {
            println!("cargo:warning=wide-touch: `{old}` is not in {file} exactly once; that button keeps its own size for a finger");
        }
    }
    text
}

/// own-strip with quick-sheet (`own`): the LED sheet's preview strip is drawn
/// by `SheetStripWindow` of ui/lab.slint and laid over the screen by the
/// firmware, as the home screen's is; the screen's own must not be created.
/// What it shows, and when, goes out as `sheet-strip-*` properties of the
/// screen, taken from the strip's own line and from the condition of the page
/// it is on, so that the window shows what the design says. The properties
/// are always added (ui/lab.slint reads them); without `own` the strip stays
/// in the screen and `sheet-strip-shown` is never true.
///
/// Why: the strip moves every 33 ms, and for the screen to redraw it cost
/// about 36 ms of every pass while the LED sheet was open (2026-12-07).
///
/// The strip is recognised by its place, which `SheetStripWindow` and
/// `SHEET_STRIP` in src/lib.rs repeat (the sheet at 8, 93; its page at 20, 0
/// in it; the strip at 0, 84 on the page): if display.slint moves it, all
/// three change. Only with quick-sheet, where an open sheet never moves.
fn sheet_strip(text: &str, own: bool) -> String {
    const STRIP: &str = "LedStrip {x:0;y:84px;width:424px;height:20px;";
    const PAGE: &str = ": Rectangle {x:20px;y:0;width:424px;height:379px;";
    const SHEET: &str = "sheet := Rectangle {";
    const WANTED: [(&str, &str, &str); 7] = [
        ("int", "effect", "0"),
        ("bool", "mixed", "false"),
        ("color", "tint", "transparent"),
        ("color", "a", "transparent"),
        ("color", "b", "transparent"),
        ("color", "c", "transparent"),
        ("float", "intensity", "0"),
    ];
    // The strip's line, and the condition of the page it is on.
    let (mut page, mut found) = (None, None);
    for line in text.lines() {
        let trimmed = line.trim();
        if let (true, Some(at)) = (trimmed.starts_with("if "), trimmed.find(PAGE)) {
            page = Some(&trimmed[3..at]);
        }
        if trimmed.starts_with(STRIP) && found.is_none() {
            found = page.map(|page| (page, &trimmed[STRIP.len()..]));
        }
    }
    if found.is_none() {
        println!("cargo:warning=no `{STRIP}` on a page `if ...{PAGE}` in display.slint: the LED sheet's strip, if there is one, is left to the screen");
    }
    let mut properties = Vec::new();
    // (`page` follows `panel` in a handler that runs later; `panel` is what
    // says which sheet is open right after a touch.)
    let shown = match found {
        Some((page, _)) if own => format!("root.sheet-covers && ({})", page.replace("root.page", "root.panel")),
        _ => "false".to_string(),
    };
    properties.push(format!("out property <bool> sheet-strip-shown: {shown};"));
    for (kind, name, without) in WANTED {
        let value = found
            .and_then(|(_, bindings)| bindings.split(';').find_map(|pair| pair.strip_prefix(name)?.strip_prefix(':')));
        if value.is_none() && found.is_some() {
            println!("cargo:warning=the LED sheet's strip has no `{name}:` in display.slint: its window shows it without");
        }
        properties.push(format!("out property <{kind}> sheet-strip-{name}: {};", value.unwrap_or(without)));
    }
    let mut out = String::with_capacity(text.len() + 1024);
    let (mut added, mut taken) = (false, false);
    for line in text.lines() {
        let trimmed = line.trim();
        let indent = &line[..line.len() - line.trim_start().len()];
        if trimmed.starts_with(SHEET) && !added {
            added = true;
            for property in &properties {
                out.push_str(&format!("{indent}{property}\n"));
            }
        }
        if own && found.is_some() && trimmed.starts_with(STRIP) && !taken {
            taken = true;
            out.push_str(&format!("{indent}if false: {trimmed}\n"));
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    if !added {
        println!("cargo:warning=display.slint has no `{SHEET}`: ui/lab.slint will not find `sheet-strip-shown`");
    }
    out
}

/// own-strip: the home screen's LED strip is drawn by `StripWindow` of
/// ui/lab.slint, laid over the screen by the firmware; the screen's own must
/// not be created. It is recognised by its place, which `StripWindow` and
/// `STRIP` in src/lib.rs repeat: if display.slint moves it, all three change.
fn without_home_strip(text: &str) -> String {
    const HOME_STRIP: &str = "LedStrip {x:325px;y:408px;width:120px;height:12px;";
    let mut out = String::with_capacity(text.len() + 16);
    let mut found = false;
    for line in text.lines() {
        if line.trim_start().starts_with(HOME_STRIP) {
            let indent = &line[..line.len() - line.trim_start().len()];
            out.push_str(indent);
            out.push_str("if false: ");
            out.push_str(line.trim_start());
            found = true;
        } else {
            out.push_str(line);
        }
        out.push('\n');
    }
    if !found {
        println!("cargo:warning=own-strip: no `{HOME_STRIP}` in display.slint; the screen draws its own strip too, perhaps elsewhere");
    }
    out
}

/// steady-layer: each of the two things that are on the screen only while
/// the layer's number changes (the outgoing number and the line under it:
/// `if root.progress<1: ...`) gets a box of its own around it, as large as
/// what it is in and drawing nothing. They look the same and lie where they
/// lay, in front of and behind the same things.
///
/// Why: when a thing is taken away, the renderer draws every later thing in
/// the same parent again (their places in the order have shifted): here from
/// the layer's name down to the lock keys' tags, 452 x 188 pixels, in one
/// frame of 180 to 200 ms at the end of every layer change. In its own box
/// the thing has nothing after it. (examples/layer_probe.rs prints the
/// rectangles. Leaving the things in place for good, at opacity 0, was
/// tried first: the renderer then redrew their boxes twice after the change
/// was over.)
///
/// The box has `x` and `y`: without them the compiler would take it out
/// again (its pass optimize_useless_rectangles).
fn steady_layer(text: &str) -> String {
    const ONLY_WHILE: &str = "if root.progress<1: ";
    let mut out = String::with_capacity(text.len() + 256);
    let mut found = 0;
    // Inside such a thing: its indentation and how many braces are open.
    let mut inside: Option<(&str, i32)> = None;
    for line in text.lines() {
        let trimmed = line.trim_start();
        if inside.is_none() && trimmed.starts_with(ONLY_WHILE) && trimmed.ends_with('{') {
            let indent = &line[..line.len() - trimmed.len()];
            out.push_str(indent);
            out.push_str("Rectangle {x:0;y:0;width:100%;height:100%;\n");
            inside = Some((indent, 0));
            found += 1;
        }
        out.push_str(line);
        out.push('\n');
        if let Some((indent, open)) = inside.as_mut() {
            *open += line.matches('{').count() as i32 - line.matches('}').count() as i32;
            if *open <= 0 {
                out.push_str(indent);
                out.push_str("}\n");
                inside = None;
            }
        }
    }
    if found != 2 || inside.is_some() {
        println!("cargo:warning=steady-layer: {found} things `{ONLY_WHILE}...` in display.slint where two were expected (the outgoing number and the line under it)");
    }
    out
}

fn main() {
    // ui/lab.slint imports "display.slint" from here. By default that is the
    // place where the screen is being edited; AGAR_UI_LAB_SRC names another.
    println!("cargo:rerun-if-env-changed=AGAR_UI_LAB_SRC");
    let source = std::env::var_os("AGAR_UI_LAB_SRC")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../ui-lab/slint"));
    let staged = PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("screen");
    staged_copy(&source, &staged);

    // Fonts and images are converted at build time and placed in flash.
    let config = slint_build::CompilerConfiguration::new()
        .embed_resources(slint_build::EmbedResourcesKind::EmbedForSoftwareRenderer)
        .with_include_paths(vec![staged]);
    slint_build::compile_with_config("ui/lab.slint", config).expect("ui/lab.slint failed to compile");
}
