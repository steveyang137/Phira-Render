use std::{
    env,
    fs::{self, File},
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
    process::ExitCode,
};

use image::{GrayImage, Luma};
use serde::{
    Deserialize, Deserializer,
    de::{Error as DeError, IgnoredAny, SeqAccess, Visitor},
};

const DEFAULT_WIDTH: usize = 640;
const DEFAULT_HEIGHT: usize = 400;

#[derive(Debug, Deserialize)]
struct JsonFrame {
    timestamp: u64,
    #[serde(default)]
    width: Option<usize>,
    #[serde(default)]
    height: Option<usize>,
    pixels: Vec<u8>,
}

#[derive(Debug)]
struct Options {
    width: usize,
    height: usize,
    scale: usize,
    limit: Option<usize>,
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            eprintln!();
            print_usage();
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let (input, output, options) = parse_args()?;
    let mut reader = BufReader::new(File::open(&input)?);
    let is_sequence = first_token(&mut reader)? == Some(b'[');

    if is_sequence {
        convert_sequence(reader, &output, &options)
    } else {
        let frame: JsonFrame = serde_json::from_reader(reader)?;
        let path = if !output.is_dir() && output.extension().is_some() {
            output
        } else {
            output.join(format!("frame_{}ms.png", frame.timestamp))
        };
        let (width, height) = frame_dimensions(&frame, &options)?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        write_png(&path, &frame, width, height, options.scale)?;
        println!(
            "wrote {} ({}x{}, timestamp={}ms)",
            path.display(),
            width * options.scale,
            height * options.scale,
            frame.timestamp
        );
        Ok(())
    }
}

fn parse_args() -> Result<(PathBuf, PathBuf, Options), Box<dyn std::error::Error>> {
    let mut args = env::args().skip(1);
    let mut positional = Vec::new();
    let mut options = Options {
        width: DEFAULT_WIDTH,
        height: DEFAULT_HEIGHT,
        scale: 1,
        limit: None,
    };

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--width" => options.width = parse_positive(&mut args, "width")?,
            "--height" => options.height = parse_positive(&mut args, "height")?,
            "--scale" => options.scale = parse_positive(&mut args, "scale")?,
            "--limit" => {
                options.limit = Some(parse_positive(&mut args, "limit")?);
            }
            "-h" | "--help" => {
                print_usage();
                return Err("help requested".into());
            }
            _ if arg.starts_with('-') => return Err(format!("unknown option {arg}").into()),
            _ => positional.push(PathBuf::from(arg)),
        }
    }

    if positional.len() != 2 {
        return Err("expected <input.json> <output.png-or-directory>".into());
    }

    Ok((positional.remove(0), positional.remove(0), options))
}

fn parse_positive(
    args: &mut impl Iterator<Item = String>,
    name: &str,
) -> Result<usize, Box<dyn std::error::Error>> {
    let value = args
        .next()
        .ok_or_else(|| format!("missing value for --{name}"))?
        .parse::<usize>()?;
    if value == 0 {
        return Err(format!("--{name} must be greater than zero").into());
    }
    Ok(value)
}

fn convert_sequence<R: std::io::Read>(
    reader: BufReader<R>,
    output_dir: &Path,
    options: &Options,
) -> Result<(), Box<dyn std::error::Error>> {
    fs::create_dir_all(output_dir)?;
    let visitor = FrameSequenceVisitor {
        output_dir,
        options,
    };
    let mut deserializer = serde_json::Deserializer::from_reader(reader);
    let written = deserializer.deserialize_seq(visitor)?;
    deserializer.end()?;

    println!("wrote {written} PNG frame(s) to {}", output_dir.display());
    Ok(())
}

struct FrameSequenceVisitor<'a> {
    output_dir: &'a Path,
    options: &'a Options,
}

impl<'de> Visitor<'de> for FrameSequenceVisitor<'_> {
    type Value = usize;

    fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("an array of frame objects")
    }

    fn visit_seq<A>(self, mut sequence: A) -> Result<Self::Value, A::Error>
    where
        A: SeqAccess<'de>,
    {
        let mut index = 0usize;
        loop {
            if self.options.limit.is_some_and(|limit| index >= limit) {
                while sequence.next_element::<IgnoredAny>()?.is_some() {}
                break;
            }
            let Some(frame) = sequence.next_element::<JsonFrame>()? else {
                break;
            };
            let (width, height) =
                frame_dimensions(&frame, self.options).map_err(A::Error::custom)?;
            let path = self
                .output_dir
                .join(format!("frame_{index:06}_t{:09}ms.png", frame.timestamp));
            write_png(&path, &frame, width, height, self.options.scale)
                .map_err(A::Error::custom)?;
            index += 1;
        }
        Ok(index)
    }
}

fn frame_dimensions(
    frame: &JsonFrame,
    options: &Options,
) -> Result<(usize, usize), Box<dyn std::error::Error>> {
    let width = frame.width.unwrap_or(options.width);
    let height = frame.height.unwrap_or(options.height);
    if width == 0 || height == 0 {
        return Err("frame dimensions must be positive".into());
    }
    let expected = width
        .checked_mul(height)
        .ok_or("frame dimensions overflow usize")?;
    if frame.pixels.len() != expected {
        return Err(format!(
            "frame at {}ms has {} pixels, expected {}x{}={expected}; pass --width/--height for a frame sequence",
            frame.timestamp,
            frame.pixels.len(),
            width,
            height,
        )
        .into());
    }
    Ok((width, height))
}

fn write_png(
    path: &Path,
    frame: &JsonFrame,
    width: usize,
    height: usize,
    scale: usize,
) -> Result<(), Box<dyn std::error::Error>> {
    let output_width = width.checked_mul(scale).ok_or("scaled width overflow")?;
    let output_height = height.checked_mul(scale).ok_or("scaled height overflow")?;
    let output_width = u32::try_from(output_width).map_err(|_| "scaled width exceeds u32")?;
    let output_height = u32::try_from(output_height).map_err(|_| "scaled height exceeds u32")?;
    let mut image = GrayImage::new(output_width, output_height);

    for y in 0..height {
        for x in 0..width {
            let value = if frame.pixels[y * width + x] == 0 {
                0
            } else {
                255
            };
            for sy in 0..scale {
                for sx in 0..scale {
                    image.put_pixel(
                        (x * scale + sx) as u32,
                        (y * scale + sy) as u32,
                        Luma([value]),
                    );
                }
            }
        }
    }

    image.save(path)?;
    Ok(())
}

fn first_token(reader: &mut impl BufRead) -> std::io::Result<Option<u8>> {
    loop {
        let bytes = reader.fill_buf()?;
        if bytes.is_empty() {
            return Ok(None);
        }
        if let Some(byte) = bytes.iter().find(|byte| !byte.is_ascii_whitespace()) {
            return Ok(Some(*byte));
        }
        let consumed = bytes.len();
        reader.consume(consumed);
    }
}

fn print_usage() {
    eprintln!(
        "Usage:\n  cargo run --bin json2png -- <input.json> <output.png> [options]\n  cargo run --bin json2png -- <frames.json> <output-dir> [options]\n\nOptions:\n  --width N   Frame-sequence width (default: 640)\n  --height N  Frame-sequence height (default: 400)\n  --scale N   Nearest-neighbor display scale (default: 1)\n  --limit N   Convert at most N frames from a sequence"
    );
}
