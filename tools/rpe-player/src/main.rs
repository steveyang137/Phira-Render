use std::{
    env,
    io::{self, BufWriter, Write},
    path::{Path, PathBuf},
    process::ExitCode,
};

use phira_renderer::{RenderConfig, Renderer, parse_rpe_file};

use serde::ser::{SerializeSeq, Serializer};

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
    let mut args = env::args().skip(1);
    let command = args.next().ok_or("missing command")?;

    match command.as_str() {
        "inspect" => {
            let chart_path = PathBuf::from(args.next().ok_or("missing chart.json path")?);
            let chart = parse_rpe_file(&chart_path)?;
            println!("RPE version: {}", chart.rpe_version);
            println!("META.offset: {} ms", chart.offset_ms);
            println!("judge lines: {}", chart.judge_lines.len());
            println!("notes: {}", chart.notes.len());
            println!("duration: {:.3} ms", chart.duration_ms);
            for warning in &chart.warnings {
                println!("warning: {warning}");
            }
            println!();
            for (id, line) in chart.judge_lines.iter().enumerate() {
                println!(
                    "line[{id}] name={:?} parent={:?} z={} notes={} events={{alpha:{}, moveX:{}, moveY:{}, rotate:{}, speed:{}}}",
                    line.name,
                    line.parent,
                    line.z_order,
                    line.note_indices.len(),
                    line.layers().map(|l| l.alpha.len()).sum::<usize>(),
                    line.layers().map(|l| l.move_x.len()).sum::<usize>(),
                    line.layers().map(|l| l.move_y.len()).sum::<usize>(),
                    line.layers().map(|l| l.rotate.len()).sum::<usize>(),
                    line.layers().map(|l| l.speed.len()).sum::<usize>(),
                );
            }
            println!();
            for (index, note) in chart.notes.iter().enumerate() {
                println!(
                    "note[{index}] line={} time={:.3}ms end={:.3}ms duration={:.3}ms type={} x={:.5} speed={:.3} above={} fake={}",
                    note.line_id,
                    note.time_ms,
                    note.end_time_ms,
                    note.duration_ms,
                    note.note_type,
                    note.position_x,
                    note.speed,
                    note.above,
                    note.fake,
                );
            }
        }
        "frame" => {
            let chart_path = PathBuf::from(args.next().ok_or("missing chart.json path")?);
            let mut timestamp = None;
            let mut ascii = false;
            for arg in args {
                match arg.as_str() {
                    "--ascii" => ascii = true,
                    _ if timestamp.is_none() => timestamp = Some(arg.parse::<u64>()?),
                    _ => return Err(format!("unexpected frame argument {arg}").into()),
                }
            }
            let timestamp = timestamp.unwrap_or(0);
            let chart = parse_rpe_file(&chart_path)?;
            let renderer = Renderer::new(&chart, RenderConfig::default())?;
            let framebuffer = renderer.frame(&chart, timestamp);
            if ascii {
                for row in framebuffer.as_rows() {
                    println!(
                        "{}",
                        row.iter()
                            .map(|pixel| if *pixel == 0 { ' ' } else { '#' })
                            .collect::<String>()
                    );
                }
            } else {
                let frame = serde_json::json!({
                    "timestamp": timestamp,
                    "width": framebuffer.width,
                    "height": framebuffer.height,
                    "pixels": framebuffer.pixels,
                });
                println!("{}", serde_json::to_string_pretty(&frame)?);
            }
        }
        "render" => {
            let chart_path = PathBuf::from(args.next().ok_or("missing chart.json path")?);
            let fps = args.next().ok_or("missing FPS")?.parse::<u32>()?;
            let output = args.next().map(PathBuf::from);
            if args.next().is_some() {
                return Err("too many render arguments".into());
            }
            let chart = parse_rpe_file(&chart_path)?;
            let renderer = Renderer::new(&chart, RenderConfig::default())?;
            let frames = renderer.frames(&chart, fps)?;
            if let Some(path) = output {
                if path.canonicalize().ok() == Some(chart_path.canonicalize()?) {
                    return Err("output path is the input chart".into());
                }
                let parent = path
                    .parent()
                    .filter(|p| !p.as_os_str().is_empty())
                    .unwrap_or(Path::new("."));
                let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
                let count = write_frames(&mut tmp, frames)?;
                tmp.persist(&path)?;
                println!("wrote {count} frames to {}", path.display());
            } else {
                write_frames(io::stdout().lock(), frames)?;
            }
        }
        "help" | "--help" | "-h" => print_usage(),
        other => return Err(format!("unknown command {other}").into()),
    }

    Ok(())
}

fn write_frames(
    output: impl Write,
    frames: impl Iterator<Item = phira_renderer::Frame>,
) -> Result<u64, Box<dyn std::error::Error>> {
    let mut writer = BufWriter::new(output);
    let mut serializer = serde_json::Serializer::new(&mut writer);
    let mut seq = serializer.serialize_seq(None)?;
    let mut count = 0;
    for frame in frames {
        seq.serialize_element(&frame)?;
        count += 1;
    }
    seq.end()?;
    writer.flush()?;
    Ok(count)
}

fn print_usage() {
    eprintln!(
        "Usage:\n  phira-renderer inspect <chart.json>\n  phira-renderer frame <chart.json> [song_time_ms] [--ascii]\n  phira-renderer render <chart.json> <fps> [output.json]"
    );
}
