//! A drawing (SVG) is drawn by a process of its own, which gives up what no drawing needs: a
//! hostile one ends itself or is stopped, and says nothing.

use std::io::Write;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// What `theseus` draws of `svg` in 40 × 20 pixels, or `None`.
fn drawn(svg: &str) -> Option<Vec<u8>> {
    let mut child = Command::new(env!("CARGO_BIN_EXE_theseus"))
        .args(["draw-svg", "40", "20"])
        .env_remove("THESEUS_UNDER")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let _ = child.stdin.take().unwrap().write_all(svg.as_bytes());
    let out = child.wait_with_output().unwrap();
    out.status.success().then_some(out.stdout)
}

fn svg(inside: &str) -> String {
    let ns = "xmlns='http://www.w3.org/2000/svg' xmlns:xlink='http://www.w3.org/1999/xlink'";
    format!("<svg {ns} viewBox='0 0 40 20'>{inside}</svg>")
}

#[test]
fn a_drawing_is_drawn() {
    let pixels = drawn(&svg("<rect width='20' height='20' fill='#ff0000'/>")).unwrap();
    assert_eq!(pixels.len(), 40 * 20 * 4);
    assert_eq!(pixels[..4], [255, 0, 0, 255]);
    assert_eq!(pixels[30 * 4..][..4], [0, 0, 0, 0]);
    assert_eq!(drawn("<svg"), None);
}

/// Each would hang or crash the program that draws it with no limits, or fill the memory.
#[test]
fn a_hostile_drawing_ends() {
    let deep = |n: usize| format!("{}{}", "<g opacity='.9'>".repeat(n), "</g>".repeat(n));
    let mut uses = String::from("<g id='a0'><rect width='9' height='9'/></g>");
    for i in 0..30 {
        let next = i + 1;
        uses += &format!("<g id='a{next}'>");
        uses += &format!("<use xlink:href='#a{i}'/>").repeat(10);
        uses += "</g>";
    }
    let mut lol = String::from("<!DOCTYPE svg [<!ENTITY a0 'lol'>");
    for i in 0..30 {
        lol += &format!("<!ENTITY a{} '{}'>", i + 1, format!("&a{i};").repeat(10));
    }
    lol += &format!("]>{}", svg("<text>&a30;</text>"));
    let noise = "<filter id='f'><feTurbulence baseFrequency='.5' numOctaves='2000000000'/>\
        </filter><rect width='40' height='20' filter='url(#f)'/>";
    let hostile = [
        ("nested", svg(&deep(200_000))),
        (
            "used by itself",
            svg("<g id='a'><use xlink:href='#a'/></g>"),
        ),
        ("used ever more", svg(&uses)),
        ("entities", lol),
        ("noise", svg(noise)),
        (
            "dashes",
            svg("<path d='M0 0L1e9 1e9' stroke='red' stroke-dasharray='1e-6'/>"),
        ),
        (
            "large",
            svg("<rect width='1e38' height='1e38' stroke='red' stroke-width='1e38'/>"),
        ),
    ];
    for (name, text) in hostile {
        let at = Instant::now();
        drawn(&text);
        // six seconds of its own time, on a computer that may be busy
        assert!(at.elapsed() < Duration::from_secs(60), "{name}");
        eprintln!("{name}: {:?}", at.elapsed());
    }
}
