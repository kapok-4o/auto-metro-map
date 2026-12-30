use auto_metro_map::{lay_out, svg, Network, Options};
use std::{fs, path::Path, process::Command};

const README: &str = include_str!("../../../README.md");

fn example(language: &str) -> &str {
    let (_, rest) = README.split_once(&format!("```{language}\n")).expect("missing README example");
    rest.split_once("\n```").expect("unclosed README example").0
}

#[test]
fn readme_network_draws_both_stations() {
    let network: Network = serde_json::from_str(example("json")).expect("invalid README network");
    let map = lay_out(&network, &Options::transit()).unwrap();
    assert_eq!(map.stations.len(), 2);
    assert_eq!(map.tracks.len(), 1);
    let drawing = svg::render(&map, &svg::Theme::light());
    assert!(drawing.starts_with("<svg"));
    assert!(drawing.contains("Harbour"));
    assert!(drawing.contains("Market"));
}

#[test]
fn a_short_badge_cannot_replace_the_line_name() {
    let mut network: serde_json::Value = serde_json::from_str(example("json")).unwrap();
    network["lines"][0].as_object_mut().unwrap().remove("name").unwrap();
    let error = serde_json::from_value::<Network>(network).unwrap_err();
    assert!(error.to_string().contains("missing field `name`"), "{error}");
}

fn run(command: &mut Command) {
    let output = command.output().unwrap();
    assert!(output.status.success(), "{command:?} failed: {}", String::from_utf8_lossy(&output.stderr));
}

fn check_draw(root: &Path, input: &Path, output: &Path) {
    // Keep the documented command and flags, redirecting only the file arguments.
    let command = example("sh").strip_prefix("cargo ").unwrap();
    let (args, flags) = command.split_once(" examples/vienna.json map.svg ").unwrap();
    run(Command::new(env!("CARGO"))
        .current_dir(root)
        .args(args.split_whitespace())
        .arg(input)
        .arg(output)
        .args(flags.split_whitespace()));
    let network: Network = serde_json::from_str(&fs::read_to_string(root.join(input)).unwrap()).unwrap();
    let map = lay_out(&network, &Options::transit()).unwrap();
    let expected = svg::render(&map, &svg::Theme::light());
    assert!(fs::read(output).unwrap() == expected.as_bytes(), "draw differs from the library for {input:?}");
}

#[test]
fn copied_examples_match_the_library() {
    let package = Path::new(env!("CARGO_MANIFEST_DIR"));
    let root = package.join("../..");
    let tmp = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let dir = tmp.join(format!("readme-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let json = dir.join("network.json");
    fs::write(&json, example("json")).unwrap();
    check_draw(&root, Path::new("examples/vienna.json"), &dir.join("vienna.svg"));
    let output = dir.join("draw.svg");
    check_draw(&root, &json, &output);

    // Compile the exact Rust block as a standalone program using the checkout and its locked dependencies.
    fs::create_dir(dir.join("src")).unwrap();
    fs::write(dir.join("src/main.rs"), example("rust")).unwrap();
    fs::copy(root.join("Cargo.lock"), dir.join("Cargo.lock")).unwrap();
    fs::write(
        dir.join("Cargo.toml"),
        format!(
            r#"[workspace]
[package]
name = "two_stops"
version = "0.0.0"
edition = "2021"
[dependencies]
auto-metro-map = {{ path = {package:?} }}
serde_json = "1"
"#
        ),
    )
    .unwrap();
    run(Command::new(env!("CARGO")).current_dir(&dir).args(["run", "--offline", "--target-dir"]).arg(tmp.parent().unwrap()));
    assert_eq!(fs::read_to_string(dir.join("map.svg")).unwrap(), fs::read_to_string(output).unwrap());
    fs::remove_dir_all(dir).unwrap();
}
