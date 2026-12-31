use auto_metro_map::{
    lay_out,
    svg::{render, render_with, RenderOptions, Theme},
    Map, Network,
};
use std::process::{Command, Stdio};

fn tiny() -> Map {
    let network: Network = serde_json::from_str(include_str!("../../../examples/tiny.json")).unwrap();
    lay_out(&network, &Default::default()).unwrap()
}

fn check_description(plain: &str, svg: &str, title: Option<&str>, description: Option<&str>) {
    let script = r#"
import json, sys
from xml.etree import ElementTree as ET

plain, svg, title, description = json.load(sys.stdin.buffer)
root = ET.fromstring(svg)
ns = "{http://www.w3.org/2000/svg}"
assert root.tag == ns + "svg"
assert root.attrib.pop("role", None) == "img"
for tag, expected in [("title", title), ("desc", description)]:
    if expected is not None:
        child = root[0]
        assert child.tag == ns + tag and not child.attrib and len(child) == 0
        assert child.text == expected, (child.text, expected)
        root.remove(child)
assert ET.tostring(root) == ET.tostring(ET.fromstring(plain))
"#;
    let mut parser = Command::new("python3").args(["-I", "-c", script]).stdin(Stdio::piped()).spawn().unwrap();
    serde_json::to_writer(parser.stdin.take().unwrap(), &(plain, svg, title, description)).unwrap();
    assert!(parser.wait().unwrap().success());
}

#[test]
fn introduction_preserves_text_and_drawing() {
    let map = tiny();
    let theme = Theme { scale: 32., ..Theme::dark() };
    let title = "地铁 \"北门\" & <السوق>\n'机场'";
    let description = "在 <市场> 换乘 '环线' & \"3\"。\r\nإلى المطار </desc>";
    let plain = render(&map, &theme);
    let options = RenderOptions { title: Some(title.into()), description: Some(description.into()) };
    let svg = render_with(&map, &theme, &options);
    check_description(&plain, &svg, Some(title), Some(description));
}

#[test]
fn empty_options_keep_the_original_bytes() {
    let map = tiny();
    let theme = Theme::light();
    let plain = render(&map, &theme);
    // Only the root role belongs to the optional map introduction.
    // Individual line signs have their own accessible names.
    let root = plain.split_once('>').unwrap().0;
    assert!(!root.contains(" role=") && !plain.contains("<title") && !plain.contains("<desc"));
    for sign in plain.split("<g data-route=").skip(1) {
        let group = sign.split_once('>').unwrap().0;
        assert!(group.contains(r#" role="img""#) && group.contains(r#" aria-label=""#));
    }
    assert_eq!(render_with(&map, &theme, &RenderOptions::default()), plain);
    let blank = RenderOptions { title: Some(" \n".into()), description: Some(String::new()) };
    assert_eq!(render_with(&map, &theme, &blank), plain);
}

#[test]
fn description_uses_the_map_name_when_available() {
    let mut map = tiny();
    map.name = "港湾 & <الخليج>".into();
    let theme = Theme::light();
    let options = RenderOptions { description: Some("Three lines".into()), ..Default::default() };
    let svg = render_with(&map, &theme, &options);
    check_description(&render(&map, &theme), &svg, Some(&map.name), Some("Three lines"));

    map.name.clear();
    let svg = render_with(&map, &theme, &options);
    check_description(&render(&map, &theme), &svg, None, Some("Three lines"));
}

#[test]
fn title_alone_needs_no_description() {
    let map = tiny();
    let theme = Theme::light();
    let options = RenderOptions { title: Some("Airport line".into()), ..Default::default() };
    let svg = render_with(&map, &theme, &options);
    check_description(&render(&map, &theme), &svg, Some("Airport line"), None);
}
