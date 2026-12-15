//! `corrode docs-site`: the source of the documentation site.
//!
//! The guides are written by hand, in `docs/guides`. The pages for the
//! commands, the tools, the project format and the lists of lamps and film
//! formats are made here from what the program itself goes by, so they
//! cannot fall behind it.

use std::fmt::Write;
use std::path::{Path, PathBuf};

use clap::CommandFactory;
use corrode_film::filmbacks::FILMBACKS;
use corrode_film::fixtures::FIXTURES;
use corrode_film::project::Project;
use serde::Serialize;
use serde_json::Value;

use crate::{Cli, Report, mcp};

const SITE: &str = "https://djynnius.github.io/corrode-3d";

#[derive(clap::Args)]
pub struct DocsArgs {
    /// The folder of the repository that holds book.toml and the guides
    #[arg(long, default_value = "docs")]
    docs: PathBuf,

    /// Where to write the site's source
    #[arg(short, long)]
    output: PathBuf,
}

#[derive(Serialize)]
pub struct Written {
    output: String,
    pages: usize,
}

impl Report for Written {
    fn print_text(&self) {
        println!(
            "Wrote {} pages. Build them with: mdbook build {}",
            self.pages, self.output
        );
    }
}

/// Words from the program made safe to put in a page: nothing in them is
/// markup, and indented lines are examples.
pub fn prose(text: &str) -> String {
    let mut page = String::new();
    let mut in_example = false;
    for line in text.lines() {
        let is_example = line.starts_with("  ") || (in_example && line.trim().is_empty());
        if is_example != in_example {
            page += if is_example { "```text\n" } else { "```\n\n" };
            in_example = is_example;
        }
        if in_example {
            page += line;
        } else {
            for (index, part) in line.split('`').enumerate() {
                if index > 0 {
                    page.push('`');
                }
                if index % 2 == 1 {
                    page += part;
                    continue;
                }
                for letter in part.chars() {
                    if "<>*[]".contains(letter) {
                        page.push('\\');
                    }
                    page.push(letter);
                }
            }
        }
        page.push('\n');
    }
    if in_example {
        page += "```\n";
    }
    page.trim_end().to_owned()
}

/// A page about one command, and what it is called.
struct CommandPage {
    name: String,
    about: String,
    text: String,
}

fn command_pages() -> Vec<CommandPage> {
    fn visit(command: &clap::Command, name: &str, pages: &mut Vec<CommandPage>) {
        let parts: Vec<_> = command
            .get_subcommands()
            .filter(|part| !part.is_hide_set() && part.get_name() != "help")
            .collect();
        if !parts.is_empty() {
            for part in parts {
                let name = format!("{name} {}", part.get_name());
                visit(part, name.trim_start(), pages);
            }
            return;
        }
        let first = |text: &str| {
            let text = text.split("\n\n").next().unwrap_or_default();
            text.replace('\n', " ").trim_end_matches('.').to_owned()
        };
        let about = command.get_about().map_or(String::new(), |a| a.to_string());
        let long = command
            .get_long_about()
            .map_or(about.clone(), |a| a.to_string());
        let stop = if long.ends_with(char::is_alphanumeric) {
            "."
        } else {
            ""
        };
        let mut text = format!("# corrode {name}\n\n{}{stop}\n\n", prose(&long));

        let mut usage = format!("corrode {name}");
        let is_shown = |arg: &&clap::Arg| {
            !arg.is_hide_set() && !["help", "version", "json"].contains(&arg.get_id().as_str())
        };
        let shown: Vec<&clap::Arg> = command.get_arguments().filter(is_shown).collect();
        let value = |arg: &clap::Arg| -> String {
            if !arg.get_action().takes_values() {
                return String::new();
            }
            let names = arg.get_value_names().unwrap_or_default();
            names.iter().map(|name| format!(" <{name}>")).collect()
        };
        for arg in &shown {
            let many = if arg.get_num_args().is_some_and(|n| n.max_values() > 1) {
                "..."
            } else {
                ""
            };
            let piece = match arg.get_long() {
                Some(long) => format!("--{long}{}{many}", value(arg)),
                None => format!("{}{many}", value(arg).trim_start()),
            };
            if arg.is_required_set() {
                let _ = write!(usage, " {piece}");
            } else if arg.is_positional() {
                let _ = write!(usage, " [{piece}]");
            }
        }
        if shown
            .iter()
            .any(|a| !a.is_required_set() && !a.is_positional())
        {
            usage += " [options]";
        }
        let _ = write!(text, "```sh\n{usage}\n```\n");

        for (heading, positional) in [("Takes", true), ("Options", false)] {
            let of_kind: Vec<_> = shown
                .iter()
                .filter(|arg| arg.is_positional() == positional)
                .collect();
            if of_kind.is_empty() {
                continue;
            }
            let _ = write!(text, "\n## {heading}\n\n");
            for arg in of_kind {
                let short = arg.get_short().map_or(String::new(), |s| format!("-{s}, "));
                let called = match arg.get_long() {
                    Some(long) => format!("{short}--{long}{}", value(arg)),
                    None => value(arg).trim_start().to_owned(),
                };
                let help = arg
                    .get_long_help()
                    .or(arg.get_help())
                    .map_or(String::new(), |help| help.to_string());
                let mut help = prose(&help).replace('\n', "\n  ");
                if help.ends_with(|last: char| last.is_alphanumeric() || "\")`".contains(last)) {
                    help.push('.');
                }
                let _ = write!(text, "- **`{called}`**");
                if !help.is_empty() {
                    let _ = write!(text, ": {help}");
                }
                if arg.get_action().takes_values() {
                    let choices: Vec<String> = arg
                        .get_possible_values()
                        .iter()
                        .filter(|choice| !choice.is_hide_set())
                        .map(|choice| format!("`{}`", choice.get_name()))
                        .collect();
                    if !choices.is_empty() {
                        let _ = write!(text, "\n  One of {}.", choices.join(", "));
                    }
                    let usual: Vec<_> = arg
                        .get_default_values()
                        .iter()
                        .map(|value| value.to_string_lossy())
                        .collect();
                    if !usual.is_empty() {
                        let _ = write!(text, "\n  The default is `{}`.", usual.join(" "));
                    }
                }
                text.push('\n');
            }
        }
        text += "\nAdd `--json` for output a program can read.\n";
        pages.push(CommandPage {
            name: name.to_owned(),
            about: first(&about),
            text,
        });
    }
    let mut command = Cli::command();
    command.build();
    let mut pages = Vec::new();
    visit(&command, "", &mut pages);
    pages
}

/// What a field of the project may hold, with links to the parts.
fn kind_of(schema: &Value) -> String {
    if let Some(name) = schema["$ref"].as_str() {
        let name = name.rsplit('/').next().unwrap_or(name);
        return format!("[{name}](#{})", name.to_lowercase());
    }
    for either in ["anyOf", "oneOf"] {
        if let Some(choices) = schema[either].as_array() {
            let kinds: Vec<_> = choices
                .iter()
                .map(kind_of)
                .filter(|kind| kind != "nothing")
                .collect();
            return kinds.join(" or ");
        }
    }
    if let Some(choices) = schema["enum"].as_array() {
        let choices: Vec<_> = choices.iter().map(|choice| format!("`{choice}`")).collect();
        return choices.join(", ");
    }
    if let Some(only) = schema.get("const") {
        return format!("`{only}`");
    }
    let name = |kind: &str| match kind {
        "string" => "text".to_owned(),
        "integer" => "whole number".into(),
        "boolean" => "true or false".into(),
        "null" => "nothing".into(),
        "array" => match (&schema["items"], schema["maxItems"].as_u64()) {
            (Value::Null, _) => "list".into(),
            (items, Some(count)) if schema["minItems"].as_u64() == Some(count) => {
                format!("{count} of {}", kind_of(items))
            }
            (items, _) => format!("list of {}", kind_of(items)),
        },
        "object" => match &schema["additionalProperties"] {
            rest @ Value::Object(_) => format!("{} by name", kind_of(rest)),
            _ => "object".into(),
        },
        other => other.to_owned(),
    };
    match &schema["type"] {
        Value::String(kind) => name(kind),
        Value::Array(kinds) => {
            let kinds: Vec<_> = kinds
                .iter()
                .filter_map(Value::as_str)
                .filter(|kind| *kind != "null")
                .map(name)
                .collect();
            kinds.join(" or ")
        }
        _ => "anything".into(),
    }
}

/// The fields of one part of the project, or the words it may be.
fn part_of_project(page: &mut String, schema: &Value) {
    if let Some(about) = schema["description"].as_str() {
        let _ = write!(page, "{}\n\n", prose(about));
    }
    let Some(fields) = schema["properties"].as_object() else {
        match schema["oneOf"].as_array() {
            Some(choices) => {
                for choice in choices {
                    let _ = write!(page, "- {}", kind_of(choice));
                    if let Some(about) = choice["description"].as_str() {
                        let _ = write!(page, ": {}", prose(about).replace('\n', " "));
                    }
                    page.push('\n');
                }
            }
            None => {
                let _ = writeln!(page, "{}", kind_of(schema));
            }
        }
        return;
    };
    let needed = schema["required"].as_array();
    for (name, field) in fields {
        let is_needed = needed.is_some_and(|all| all.iter().any(|one| one == name.as_str()));
        let _ = write!(page, "- **`{name}`** ({}", kind_of(field));
        match field.get("default") {
            _ if is_needed => page.push_str(", needed"),
            Some(Value::Null) | None => {}
            Some(Value::String(text)) if text.is_empty() => {}
            Some(Value::Array(list)) if list.is_empty() => {}
            Some(usual) => {
                let _ = write!(page, ", default `{usual}`");
            }
        }
        page.push(')');
        if let Some(about) = field["description"].as_str() {
            let _ = write!(page, ": {}", prose(about).replace('\n', "\n  "));
        }
        page.push('\n');
    }
}

fn project_page() -> String {
    let schema = Project::schema();
    let mut page = String::from(
        "# Project format\n\nA project is one JSON file. `corrode schema` prints this as JSON \
         Schema, and `corrode validate` checks a file against it. Lengths are metres, Y is up, \
         and figures face +Z until turned. [Projects and shots](../topics/projects-and-shots.md) \
         explains how the parts work together.\n\n## The file\n\n",
    );
    part_of_project(&mut page, &schema);
    for (name, part) in schema["$defs"].as_object().into_iter().flatten() {
        let _ = write!(page, "\n## {name}\n\n");
        part_of_project(&mut page, part);
    }
    page
}

fn lists_page() -> String {
    let mut page = String::from(
        "# Lamps and film formats\n\n## Lamps\n\nWhat a light's `fixture` can name. The figures \
         are typical for each class of lamp, not any maker's.\n\n\
         | Name | Lamp | Lumens | Beam | Colour |\n|---|---|---|---|---|\n",
    );
    for lamp in FIXTURES {
        let beam = lamp
            .cone_deg
            .map_or("all round".into(), |cone| format!("{cone}°"));
        let _ = writeln!(
            page,
            "| `{}` | {} | {} | {beam} | {} K |",
            lamp.id, lamp.description, lamp.lumens, lamp.kelvin
        );
    }
    page += "\n## Film and sensor formats\n\nWhat `filmback` can name, in a project's `camera` \
             or with `--filmback`. Any other size can be given in millimetres, such as \
             `27.99x19.22`.\n\n| Name | Format | Size |\n|---|---|---|\n";
    for format in FILMBACKS {
        let _ = writeln!(
            page,
            "| `{}` | {} | {} x {} mm |",
            format.id, format.description, format.filmback.width_mm, format.filmback.height_mm
        );
    }
    page
}

fn guides(folder: &Path, within: &Path, found: &mut Vec<PathBuf>) -> Result<(), String> {
    let failed = |error| format!("could not read {}: {error}", folder.display());
    for entry in std::fs::read_dir(folder).map_err(failed)? {
        let entry = entry.map_err(failed)?;
        let name = within.join(entry.file_name());
        if entry.path().is_dir() {
            guides(&entry.path(), &name, found)?;
        } else {
            found.push(name);
        }
    }
    Ok(())
}

/// Every file of the site's source: its place, and what is in it.
fn site(docs: &Path) -> Result<Vec<(PathBuf, Vec<u8>)>, String> {
    let read = |path: PathBuf| {
        std::fs::read(&path).map_err(|error| format!("could not read {}: {error}", path.display()))
    };
    let mut names = Vec::new();
    guides(&docs.join("guides"), Path::new(""), &mut names)?;
    names.sort();
    let mut files = vec![("book.toml".into(), read(docs.join("book.toml"))?)];
    let mut summary = String::new();
    for name in names {
        let mut bytes = read(docs.join("guides").join(&name))?;
        if name.extension().is_some_and(|end| end == "md") {
            // Git may have given the lines Windows endings.
            bytes.retain(|byte| *byte != b'\r');
        }
        if name == Path::new("SUMMARY.md") {
            summary = String::from_utf8(bytes).map_err(|_| "SUMMARY.md is not text")?;
        } else {
            files.push((Path::new("src").join(name), bytes));
        }
    }
    for (name, page) in [
        ("project-format", project_page()),
        ("lamps-and-formats", lists_page()),
        ("tools", mcp::page()),
    ] {
        files.push((format!("src/reference/{name}.md").into(), page.into_bytes()));
    }
    summary += "\n# Commands\n\n";
    let mut index = String::new();
    for page in command_pages() {
        let file = format!("commands/{}", page.name.replace(' ', "-"));
        let _ = writeln!(summary, "- [{}]({file}.md)", page.name);
        let _ = writeln!(
            index,
            "- [corrode {}]({SITE}/{file}.html): {}",
            page.name, page.about
        );
        files.push((format!("src/{file}.md").into(), page.text.into_bytes()));
    }

    // The same again for agents: an index, and everything in one file.
    let mut short = format!(
        "# corrode 3D\n\n> A light 3D renderer for film previsualisation, directed by AI agents. \
         A project is a JSON file of sets and shots in film terms; Corrode works out the cameras, \
         answers questions about each shot, and renders it. Every command has --json output, and \
         most are tools over the Model Context Protocol.\n\n- [Everything in one \
         file]({SITE}/llms-full.txt)\n"
    );
    let mut full = String::new();
    for line in summary.lines() {
        if let Some(heading) = line.strip_prefix("# ").filter(|h| *h != "Summary") {
            let _ = write!(short, "\n## {heading}\n\n");
            if heading == "Commands" {
                short += &index;
            }
        }
        let Some((title, link)) = line
            .trim_start_matches("- ")
            .strip_prefix('[')
            .and_then(|rest| rest.strip_suffix(')')?.split_once("]("))
        else {
            continue;
        };
        if !link.starts_with("commands/") {
            let address = link
                .replace("README.md", "index.html")
                .replace(".md", ".html");
            let _ = writeln!(short, "- [{title}]({SITE}/{address})");
        }
        let (_, page) = files
            .iter()
            .find(|(name, _)| *name == Path::new("src").join(link))
            .ok_or_else(|| format!("SUMMARY.md lists {link}, which is not there"))?;
        full += &String::from_utf8_lossy(page);
        full += "\n\n";
    }
    files.push(("src/SUMMARY.md".into(), summary.into_bytes()));
    files.push(("src/llms.txt".into(), short.into_bytes()));
    files.push(("src/llms-full.txt".into(), full.into_bytes()));
    Ok(files)
}

pub fn run(args: &DocsArgs) -> Result<Written, String> {
    let files = site(&args.docs)?;
    for (name, bytes) in &files {
        let path = args.output.join(name);
        let failed = |error| format!("could not write {}: {error}", path.display());
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder).map_err(failed)?;
        }
        std::fs::write(&path, bytes).map_err(failed)?;
    }
    Ok(Written {
        output: args.output.display().to_string(),
        pages: files
            .iter()
            .filter(|(name, _)| name.extension().is_some_and(|end| end == "md"))
            .count()
            - 1,
    })
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use clap::Parser;

    use super::*;

    fn pages() -> Vec<(PathBuf, String)> {
        let docs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs");
        site(&docs)
            .unwrap()
            .into_iter()
            .filter(|(name, _)| name.extension().is_some_and(|end| end == "md"))
            .map(|(name, bytes)| (name, String::from_utf8(bytes).unwrap()))
            .collect()
    }

    /// The commands in a block of shell, each as its words.
    fn commands(block: &str) -> Vec<Vec<String>> {
        let mut found = Vec::new();
        let (mut words, mut word) = (Vec::new(), None::<String>);
        let mut quote = None;
        let mut letters = block.chars().peekable();
        while let Some(letter) = letters.next() {
            match (quote, letter) {
                (Some(open), _) if letter == open => quote = None,
                (Some(_), _) => word.get_or_insert_default().push(letter),
                (None, '\'' | '"') => {
                    quote = Some(letter);
                    word.get_or_insert_default();
                }
                (None, '\\') if letters.peek() == Some(&'\n') => {
                    letters.next();
                }
                (None, '#') if word.is_none() => {
                    while letters.peek().is_some_and(|next| *next != '\n') {
                        letters.next();
                    }
                }
                (None, ' ' | '\n') => {
                    words.extend(word.take());
                    if letter == '\n' && !words.is_empty() {
                        found.push(std::mem::take(&mut words));
                    }
                }
                (None, _) => word.get_or_insert_default().push(letter),
            }
        }
        words.extend(word);
        if !words.is_empty() {
            found.push(words);
        }
        found
    }

    #[test]
    fn every_command_line_in_the_guides_is_one_corrode_takes() {
        let mut count = 0;
        for (name, text) in pages() {
            if name.starts_with("src/commands") {
                continue;
            }
            for block in text.split("```sh\n").skip(1) {
                for line in commands(block.split("```").next().unwrap()) {
                    if line[0] == "corrode" {
                        count += 1;
                        if let Err(error) = Cli::try_parse_from(&line) {
                            panic!("{}: {line:?}: {error}", name.display());
                        }
                    }
                }
            }
        }
        assert!(count > 60, "only {count} were found");
    }

    #[test]
    fn links_lead_somewhere_and_every_page_is_listed() {
        let docs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs");
        let names: HashSet<PathBuf> = site(&docs).unwrap().into_iter().map(|f| f.0).collect();
        let pages = pages();
        let (_, summary) = pages.iter().find(|p| p.0.ends_with("SUMMARY.md")).unwrap();
        for (name, text) in &pages {
            let place = name.strip_prefix("src").unwrap().to_str().unwrap();
            let place = place.replace('\\', "/");
            let is_listed = summary.contains(&format!("({place})"));
            assert!(is_listed || place == "SUMMARY.md", "{place} is not listed");
            for link in text.split("](").skip(1) {
                let link = link.split(')').next().unwrap();
                let file = link.split('#').next().unwrap();
                // The viewer is put there when the site is published.
                if file.is_empty() || link.contains("://") || link.contains("viewer/index.html") {
                    continue;
                }
                let mut path = name.parent().unwrap().to_owned();
                for step in Path::new(file) {
                    if step == ".." {
                        path.pop();
                    } else {
                        path.push(step);
                    }
                }
                assert!(names.contains(&path), "{place} links to {link}");
            }
        }
    }

    #[test]
    fn pages_are_made_from_what_the_program_goes_by() {
        let pages = pages();
        let page = |name: &str| &pages.iter().find(|p| p.0 == Path::new(name)).unwrap().1;
        let shot = page("src/commands/shot.md");
        assert!(shot.contains("corrode shot <PROJECT> <SHOT>"), "{shot}");
        assert!(shot.contains("--renderer"));
        assert!(shot.contains("counting from 0.\n  The default is `0`."));
        assert!(page("src/commands/shotlist-images.md").contains("--rows"));
        let format = page("src/reference/project-format.md");
        assert!(format.contains("**`subject`**") && format.contains("medium-close-up"));
        assert!(!format.contains("(anything"), "{format}");
        assert!(page("src/reference/lamps-and-formats.md").contains("fresnel-1k"));
        assert!(page("src/reference/tools.md").contains("corrode_compare"));
        assert!(!pages.iter().any(|p| p.0.ends_with("docs-site.md")));
    }

    #[test]
    fn words_are_not_taken_for_markup_and_examples_keep_their_shape() {
        assert_eq!(prose("a <b> `<c>` [d]"), "a \\<b\\> `<c>` \\[d\\]");
        assert_eq!(
            prose("Such as:\n\n  {\"a\": 1}\n\nAnd more."),
            "Such as:\n\n```text\n  {\"a\": 1}\n\n```\n\nAnd more."
        );
    }
}
