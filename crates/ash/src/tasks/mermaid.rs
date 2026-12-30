//! Files with Mermaid diagrams.

use super::Tasks;
use crate::{AshError, Result};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// How a diagram is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Format {
    /// The text of the diagram.
    Plain,
    /// The text in a code block.
    Markdown,
    /// Rendered by the Mermaid CLI.
    Image(&'static str),
}
impl Format {
    pub fn parse(format: &str) -> Result<Self> {
        Ok(match format {
            "plain" => Format::Plain,
            "md" => Format::Markdown,
            other => Format::image(other).ok_or_else(|| {
                AshError::framework(format!(
                    "Invalid format `{format}`.\n\n\
                     Valid options are `plain`, `md`, `svg`, `pdf` or `png`."
                ))
            })?,
        })
    }
    pub fn image(format: &str) -> Option<Self> {
        ["svg", "pdf", "png"].into_iter().find(|known| *known == format).map(Format::Image)
    }
    fn extension(self) -> &'static str {
        match self {
            Format::Plain => "mmd",
            Format::Markdown => "md",
            Format::Image(extension) => extension,
        }
    }
}

pub(super) fn code_block(diagram: &str) -> String {
    format!("```mermaid\n{}\n```\n", diagram.trim_end())
}

impl Tasks<'_> {
    /// Writes a diagram to a file next to the definition that it is about.
    pub(super) fn generate_diagram(
        &mut self,
        (source, name): (Option<&str>, &str),
        suffix: &str,
        format: Format,
        diagram: &str,
        message: &str,
    ) -> Result<()> {
        let source = source.and_then(locate);
        let file = diagram_file(source.as_deref(), name, suffix, format.extension());
        match format {
            Format::Plain => write(&file, diagram)?,
            Format::Markdown => write(&file, &code_block(diagram))?,
            Format::Image(_) => create_image(&file, diagram)?,
        }
        self.say(format!("{message} ({})", file.display()));
        Ok(())
    }
}

pub(super) fn write(file: &Path, content: &str) -> Result<()> {
    std::fs::write(file, content).map_err(|error| {
        AshError::framework(format!("Could not write {}: {error}", file.display()))
    })
}

/// The path of a source file, relative to the current directory if possible.
///
/// `file!()` is relative to the root of the workspace, which is this directory or one above it.
pub(super) fn locate(source: &str) -> Option<PathBuf> {
    let current = std::env::current_dir().ok()?;
    let path = current.ancestors().map(|dir| dir.join(source)).find(|path| path.is_file())?;
    Some(path.strip_prefix(&current).map(Path::to_path_buf).unwrap_or(path))
}

/// `src/support.rs` and `support` become `src/support-<suffix>.<extension>`. Files with another
/// name than the definition can contain several of them, so both names are used.
fn diagram_file(source: Option<&Path>, name: &str, suffix: &str, extension: &str) -> PathBuf {
    let stem = source.and_then(|source| source.file_stem()).and_then(|stem| stem.to_str());
    let stem = match stem {
        Some(stem) if stem != name && !["main", "lib", "mod"].contains(&stem) => {
            format!("{stem}-{name}")
        }
        _ => name.to_owned(),
    };
    let directory = source.and_then(Path::parent).unwrap_or(Path::new(""));
    directory.join(format!("{stem}-{suffix}.{extension}"))
}

/// Renders a diagram with the Mermaid CLI. A `mermaidConfig.json` in the current directory is used.
pub(super) fn create_image(file: &Path, diagram: &str) -> Result<()> {
    let mut command = Command::new(if cfg!(windows) { "mmdc.cmd" } else { "mmdc" });
    command.args(["--input", "-", "--output"]).arg(file).arg("--pdfFit");
    let config = Path::new("mermaidConfig.json");
    if config.exists() {
        command.arg("--configFile").arg(config);
    }
    command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let failed = |error: std::io::Error| match error.kind() {
        ErrorKind::NotFound => AshError::framework(
            "Images need the Mermaid CLI, but `mmdc` is not installed.\n\n\
             See https://github.com/mermaid-js/mermaid-cli",
        ),
        _ => AshError::framework(format!("Could not run `mmdc`: {error}")),
    };
    let mut child = command.spawn().map_err(failed)?;
    if let Some(mut input) = child.stdin.take() {
        // When this fails, the output says why
        _ = input.write_all(diagram.as_bytes());
    }
    let output = child.wait_with_output().map_err(failed)?;
    if output.status.success() {
        return Ok(());
    }
    Err(AshError::framework(format!(
        "Creating Mermaid diagram {} failed ({})\n{}{}",
        file.display(),
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diagrams_are_next_to_the_source() {
        let file = |source: Option<&str>, name| {
            diagram_file(source.map(Path::new), name, "chart", "mmd").display().to_string()
        };
        assert_eq!(file(Some("src/support.rs"), "support"), "src/support-chart.mmd");
        assert_eq!(file(Some("src/support/mod.rs"), "support"), "src/support/support-chart.mmd");
        assert_eq!(file(Some("src/main.rs"), "support"), "src/support-chart.mmd");
        assert_eq!(file(Some("src/tickets.rs"), "comment"), "src/tickets-comment-chart.mmd");
        assert_eq!(file(None, "support"), "support-chart.mmd");
    }
    #[test]
    fn formats() {
        assert_eq!(Format::parse("md").unwrap(), Format::Markdown);
        assert_eq!(Format::parse("svg").unwrap(), Format::Image("svg"));
        let error = Format::parse("gif").unwrap_err().to_string();
        assert!(error.contains("Invalid format `gif`."), "{error}");
        assert_eq!(code_block("a\n"), "```mermaid\na\n```\n");
    }
}
