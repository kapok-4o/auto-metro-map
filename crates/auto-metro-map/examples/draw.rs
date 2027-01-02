//! Draws one network: `cargo run --release --example draw -- examples/tiny.json out.svg`

use auto_metro_map::{lay_out_detailed, lay_out_with_route, svg, Network, Options, RouteSkeleton, StopMarker, Style};
use std::{
    env,
    error::Error,
    fs,
    io::{self, Read},
    process::ExitCode,
    time::Instant,
};

#[path = "draw/bilingual.rs"]
mod bilingual;
#[path = "draw/check.rs"]
mod check;

const HELP: &str = "\
Usage: draw <network.json> <map.svg> [options]
       draw --check [--json] [network.json|-]

  --language <code>   Station names, e.g. zh-Hans (defaults to the main names)
  --bilingual <code>  Lay out main names followed by translations, e.g. --bilingual en
                      Skip missing, blank or identical translations. Cannot be used with --language.
  --aspect <ratio>    Positive page width/height ratio, e.g. 0.72 for portrait
  --fold-tails        Fold long outer branches on large maps (default)
  --no-fold-tails     Keep the natural outer branches
  --fold-aspect <r>   Try folding outer branches on a sheet with width/height r
  --text-size <size>  Positive text height in grid cells (default 0.3)
  --spread <value>    Unitless fraction from 0 (true distances) to 1 (even spacing), default 0.6
  --style <style>     schematic (default), classic or transit
  --stop-marker <m>   dot (default) or tick for schematic stops
  --route <file>      Load a checked route skeleton instead of searching
  --dark              Use dark paper
  --check             Validate input without laying out or writing an SVG
  --json              Print --check diagnostics as stable JSON
  -h, --help          Show this help";

struct Args {
    input: String,
    output: String,
    options: Options,
    bilingual: Option<String>,
    dark: bool,
    check: bool,
    machine: bool,
    route: Option<String>,
}

fn positive(flag: &str, value: &str) -> Result<f64, String> {
    value
        .parse::<f64>()
        .ok()
        .filter(|n| n.is_finite() && *n > 0.)
        .ok_or_else(|| format!("{flag} requires a positive finite number"))
}

fn parse(mut args: impl Iterator<Item = String>) -> Result<Option<Args>, String> {
    let mut paths = Vec::new();
    let mut options = Options::default();
    let mut bilingual = None;
    let mut dark = false;
    let mut check = false;
    let mut machine = false;
    let mut route = None;
    while let Some(flag) = args.next() {
        let mut value = || args.next().ok_or_else(|| format!("{flag} requires a value"));
        match flag.as_str() {
            "-h" | "--help" => return Ok(None),
            "--language" | "--bilingual" => {
                let code = value()?;
                if !code.starts_with(|c: char| c.is_ascii_alphabetic())
                    || !code.split('-').all(|part| !part.is_empty() && part.bytes().all(|c| c.is_ascii_alphanumeric()))
                {
                    return Err(format!("{flag} requires a language code such as zh-Hans"));
                }
                if flag == "--language" {
                    options.language = code;
                } else if bilingual.replace(code).is_some() {
                    return Err("--bilingual can only be specified once".into());
                }
            }
            "--aspect" => options.target_aspect_ratio = Some(positive(&flag, &value()?)?),
            "--fold-tails" => {
                options.fold_tails = true;
                options.fold_aspect_ratio.get_or_insert(4. / 3.);
            }
            "--no-fold-tails" => options.fold_tails = false,
            "--fold-aspect" => options.fold_aspect_ratio = Some(positive(&flag, &value()?)?),
            "--text-size" => options.text_size = positive(&flag, &value()?)?,
            "--spread" => {
                options.spread = value()?
                    .parse::<f64>()
                    .ok()
                    .filter(|n| (0. ..=1.).contains(n))
                    .ok_or("--spread must be between 0 and 1 inclusive")?;
            }
            "--stop-marker" => {
                options.stop_marker = match value()?.as_str() {
                    "tick" => StopMarker::Tick,
                    "dot" => StopMarker::Dot,
                    _ => return Err("--stop-marker requires tick or dot".into()),
                }
            }
            "--style" => {
                options.style = match value()?.as_str() {
                    "schematic" => Style::Schematic,
                    "transit" => Style::Transit,
                    "classic" => Style::Classic,
                    _ => return Err("--style requires schematic, transit or classic".into()),
                }
            }
            "--route" => {
                if route.replace(value()?).is_some() {
                    return Err("--route can only be specified once".into());
                }
            }
            "--dark" => dark = true,
            "--check" => check = true,
            "--json" => machine = true,
            "--" => {
                paths.extend(args);
                break;
            }
            "-" => paths.push(flag),
            _ if flag.starts_with('-') => return Err(format!("unknown option {flag}")),
            _ => paths.push(flag),
        }
    }
    if bilingual.is_some() && !options.language.is_empty() {
        return Err("--bilingual and --language cannot be used together".into());
    }
    let (input, output) = if check {
        match paths.as_slice() {
            [] => ("-".into(), String::new()),
            [input] => (input.clone(), String::new()),
            _ => return Err("--check expects one input JSON path or -".into()),
        }
    } else {
        let [input, output] = paths.try_into().map_err(|_| "expected an input JSON path and an output SVG path")?;
        (input, output)
    };
    if route.is_some() && bilingual.is_some() {
        return Err("--route cannot be combined with --bilingual".into());
    }
    Ok(Some(Args { input, output, options, bilingual, dark, check, machine, route }))
}

fn draw(network: &Network, args: &Args) -> Result<(String, String), Box<dyn Error>> {
    let options = &args.options;
    let start = Instant::now();
    let layout = match (&args.bilingual, &args.route) {
        (None, Some(path)) => {
            let route: RouteSkeleton = serde_json::from_slice(&fs::read(path)?)?;
            lay_out_with_route(network, &route, options).map_err(|error| -> Box<dyn Error> { error.into() })?
        }
        (Some(code), None) => bilingual::layout(network, options, code)?,
        (None, None) => lay_out_detailed(network, options)?,
        (Some(_), Some(_)) => return Err("--route cannot be combined with --bilingual".into()),
    };
    let took = start.elapsed();
    eprintln!("laid out in {took:.1?}");

    let mut theme = if args.dark { svg::Theme::dark() } else { svg::Theme::light() };
    theme.text_size = options.text_size;
    // Keep measurements at the top level for the report comparison tool.
    let mut report = serde_json::to_value(layout.report)?;
    report["language"] = options.language.as_str().into();
    report["text_size"] = options.text_size.into();
    report["spread"] = options.spread.into();
    report["target_aspect_ratio"] = options.target_aspect_ratio.into();
    if let Some(ratio) = options.fold_aspect_ratio {
        report["fold_aspect_ratio"] = ratio.into();
    }
    report["fold_tails"] = options.fold_tails.into();
    report["aspect"] = serde_json::to_value(layout.map.aspect)?;
    report["dark"] = args.dark.into();
    report["stop_marker"] = serde_json::to_value(options.stop_marker)?;
    report["style"] = serde_json::to_value(options.style)?;
    report["bilingual"] = args.bilingual.is_some().into();
    if let Some(code) = &args.bilingual {
        report["bilingual_language"] = code.as_str().into();
    }
    Ok((svg::render(&layout.map, &theme), serde_json::to_string_pretty(&report)?))
}

fn print_check(report: &check::Report, machine: bool) -> Result<(), Box<dyn Error>> {
    if machine {
        println!("{}", serde_json::to_string_pretty(report)?);
    } else if report.ok {
        println!("input is valid");
    } else {
        for error in &report.errors {
            match error {
                check::Diagnostic::Syntax { line, column } => eprintln!("draw: invalid JSON at line {line}, column {column}"),
                check::Diagnostic::Type { path, message } => eprintln!("draw: {message} at {path}"),
                check::Diagnostic::Semantic { code, path } => eprintln!("draw: {code} at {path}"),
            }
        }
    }
    Ok(())
}

fn main() -> Result<ExitCode, Box<dyn Error>> {
    let args = match parse(env::args().skip(1)) {
        Ok(Some(args)) => args,
        Ok(None) => {
            println!("{HELP}");
            return Ok(ExitCode::SUCCESS);
        }
        Err(message) => {
            eprintln!("draw: {message}\n\n{HELP}");
            return Ok(ExitCode::FAILURE);
        }
    };
    if args.check {
        let mut input = Vec::new();
        if args.input == "-" {
            io::stdin().read_to_end(&mut input)?;
        } else {
            input = fs::read(&args.input)?;
        }
        let report = check::check(&input);
        print_check(&report, args.machine)?;
        return Ok(if report.ok { ExitCode::SUCCESS } else { ExitCode::FAILURE });
    }
    if let Ok(output) = fs::canonicalize(&args.output) {
        if output == fs::canonicalize(&args.input)? {
            return Err("input JSON and output SVG must be different files".into());
        }
    }
    let network = serde_json::from_str(&fs::read_to_string(args.input.as_str())?)?;
    let (svg, report) = match draw(&network, &args) {
        Ok(drawing) => drawing,
        Err(error) => {
            eprintln!("draw: {error}");
            return Ok(ExitCode::FAILURE);
        }
    };
    fs::write(args.output, svg)?;
    println!("{report}");
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use super::*;
    use auto_metro_map::quality;

    fn parse_args(args: &[&str]) -> Result<Option<Args>, String> {
        parse(args.iter().map(|s| s.to_string()))
    }

    fn check_vienna(cli: &[&str], options: Options, dark: bool) -> (String, serde_json::Value) {
        let args = parse_args(cli).unwrap().unwrap();
        assert_eq!(args.input, "vienna.json");
        assert_eq!(args.output, "map.svg");
        let network = serde_json::from_str(include_str!("../../../examples/vienna.json")).unwrap();
        let (svg, json) = draw(&network, &args).unwrap();

        let expected = lay_out_detailed(&network, &options).unwrap();
        let mut theme = if dark { svg::Theme::dark() } else { svg::Theme::light() };
        theme.text_size = options.text_size;
        assert!(svg.as_bytes() == svg::render(&expected.map, &theme).as_bytes());

        let legacy: quality::Report = serde_json::from_str(&json).unwrap();
        assert_eq!(serde_json::to_value(legacy).unwrap(), serde_json::to_value(expected.report).unwrap());
        let report: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(report["language"], options.language);
        assert_eq!(report["text_size"], options.text_size);
        assert_eq!(report["spread"], options.spread);
        assert_eq!(report["dark"], dark);
        assert_eq!(report["target_aspect_ratio"], serde_json::json!(options.target_aspect_ratio));
        assert_eq!(report["aspect"], serde_json::json!(expected.map.aspect));
        (svg, report)
    }

    #[test]
    fn ticks_cli_option() {
        let args = parse_args(&["in", "out"]).unwrap().unwrap();
        assert_eq!(args.options.stop_marker, StopMarker::Dot);
        for mode in ["tick", "dot"] {
            let args = parse_args(&["in", "out", "--stop-marker", mode]).unwrap().unwrap();
            let options = serde_json::to_value(args.options).unwrap();
            assert_eq!(options["stop_marker"].as_str().unwrap_or("dot"), mode);
        }
        assert!(parse_args(&["in", "out", "--stop-marker", "ring"]).is_err());
        assert!(parse_args(&["in", "out", "--stop-marker"]).is_err());
    }

    #[test]
    fn two_paths_keep_the_default_drawing() {
        check_vienna(&["vienna.json", "map.svg"], Options::default(), false);
    }

    #[test]
    fn bilingual_uses_the_requested_translation_after_the_main_name() {
        let args = parse_args(&["in", "out", "--bilingual", "zh-Hans"]).unwrap().unwrap();
        let network = serde_json::from_str(include_str!("../../../examples/vienna.json")).unwrap();
        let (svg, report) = draw(&network, &args).unwrap();
        assert!(svg.contains("Ottakring 奥塔克灵"));
        let report: serde_json::Value = serde_json::from_str(&report).unwrap();
        assert_eq!(report["bilingual"], true);
        assert_eq!(report["bilingual_language"], "zh-Hans");
        assert_eq!(report["hard_violations"], 0);
    }

    #[test]
    fn bilingual_requires_one_code_and_excludes_language_in_either_order() {
        for (first, second) in [("--language", "--bilingual"), ("--bilingual", "--language")] {
            let err = parse_args(&["in", "out", first, "ja", second, "en"]).err().unwrap();
            assert!(err.contains("--language") && err.contains("--bilingual"));
        }
        assert!(parse_args(&["in", "out", "--bilingual", "en", "--bilingual", "ja"]).is_err());
        assert!(parse_args(&["in", "out", "--bilingual"]).is_err());
        for code in ["", "  ", "--dark", "12", "zh-", "en_US", "zh--Hans"] {
            assert!(parse_args(&["in", "out", "--bilingual", code]).is_err(), "{code}");
        }
    }

    #[test]
    fn chinese_names_and_custom_size_on_dark_paper() {
        let (svg, _) = check_vienna(
            &["vienna.json", "map.svg", "--language", "zh-Hans", "--text-size", "0.35", "--spread", "0.55", "--dark"],
            Options { language: "zh-Hans".into(), text_size: 0.35, spread: 0.55, ..Options::default() },
            true,
        );
        assert!(svg.contains("奥塔克灵"));
    }

    #[test]
    fn portrait_reports_the_fitted_page() {
        let (_, report) = check_vienna(
            &["--aspect", "0.72", "vienna.json", "map.svg"],
            Options { target_aspect_ratio: Some(0.72), ..Options::default() },
            false,
        );
        assert!(report["aspect"]["actual"].as_f64().unwrap() < 1.);
    }

    #[test]
    fn invalid_arguments_fail_before_drawing() {
        for flag in ["--text-size", "--aspect", "--fold-aspect", "--spread"] {
            for value in ["-1", "NaN", "inf", "1e999", "abc", ""] {
                assert!(parse_args(&["in", "out", flag, value]).is_err(), "{flag} {value}");
            }
        }
        for (flag, value) in [
            ("--aspect", "0"),
            ("--text-size", "0"),
            ("--spread", "1.01"),
            ("--language", " "),
            ("--language", "--dark"),
            ("--style", "unknown"),
        ] {
            assert!(parse_args(&["in", "out", flag, value]).is_err(), "{flag} {value}");
        }
        for arg in ["--language", "--aspect", "--text-size", "--spread", "--style", "--unknown", "extra"] {
            assert!(parse_args(&["in", "out", arg]).is_err(), "{arg}");
        }
        assert!(parse_args(&["in", "--dark"]).is_err());
    }

    #[test]
    fn fold_aspect_overrides_the_four_by_three_preset() {
        let ratio = |args: &[&str]| parse_args(args).unwrap().unwrap().options.fold_aspect_ratio;
        assert_eq!(ratio(&["in", "out"]), None);
        assert_eq!(ratio(&["in", "out", "--fold-tails"]), Some(4. / 3.));
        assert_eq!(ratio(&["in", "out", "--fold-aspect", "0.75", "--fold-tails"]), Some(0.75));
        assert_eq!(ratio(&["in", "out", "--fold-tails", "--fold-aspect", "0.75"]), Some(0.75));
        assert!(parse_args(&["in", "out"]).unwrap().unwrap().options.fold_tails);
        assert!(!parse_args(&["in", "out", "--no-fold-tails"]).unwrap().unwrap().options.fold_tails);
    }

    #[test]
    fn check_accepts_standard_input_without_an_output_path() {
        assert!(parse_args(&["--check", "-"]).is_ok());
    }
}
