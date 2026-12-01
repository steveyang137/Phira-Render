use std::{
    env, fs,
    io::{BufWriter, Write},
    path::{Path, PathBuf},
    process::{Command, ExitCode, Stdio},
};

use phira_renderer::{RenderConfig, Renderer, parse_rpe_file};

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
    let chart_path = PathBuf::from(args.next().ok_or("missing chart.json path")?);
    let fps = args.next().ok_or("missing FPS")?.parse::<u32>()?;
    if fps == 0 {
        return Err("FPS must be greater than zero".into());
    }
    let output_path = PathBuf::from(args.next().ok_or("missing output.mp4 path")?);
    if args.next().is_some() {
        return Err("too many arguments".into());
    }

    let chart = parse_rpe_file(&chart_path)?;
    let renderer = Renderer::new(&chart, RenderConfig::default())?;
    let width = renderer.config.width;
    let height = renderer.config.height;
    let frames = renderer.frames(&chart, fps)?;
    if output_path.canonicalize().ok() == Some(chart_path.canonicalize()?) {
        return Err("output path is the input chart".into());
    }

    if let Some(parent) = output_path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }

    let parent = output_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let tmp = tempfile::Builder::new()
        .suffix(".mp4")
        .tempfile_in(parent)?;
    let mut ffmpeg = Command::new("ffmpeg")
        .arg("-y")
        .arg("-hide_banner")
        .arg("-loglevel")
        .arg("warning")
        .arg("-f")
        .arg("rawvideo")
        .arg("-pixel_format")
        .arg("gray")
        .arg("-video_size")
        .arg(format!("{width}x{height}"))
        .arg("-framerate")
        .arg(fps.to_string())
        .arg("-i")
        .arg("-")
        .arg("-an")
        .arg("-c:v")
        .arg("libx264")
        .arg("-preset")
        .arg("veryfast")
        .arg("-crf")
        .arg("22")
        .arg("-pix_fmt")
        .arg("yuv420p")
        .arg("-movflags")
        .arg("+faststart")
        .arg(tmp.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::inherit())
        .spawn()?;

    let stdin = ffmpeg.stdin.take().ok_or("failed to open FFmpeg stdin")?;
    let mut pipe = BufWriter::with_capacity(width.saturating_mul(height), stdin);
    let mut gray_frame = vec![0u8; width.saturating_mul(height)];
    let mut frame_count = 0u64;
    let write_result = (|| -> std::io::Result<()> {
        for frame in frames {
            for (output, pixel) in gray_frame.iter_mut().zip(frame.pixels) {
                *output = if pixel == 0 { 0 } else { 255 };
            }
            pipe.write_all(&gray_frame)?;
            frame_count += 1;
        }
        pipe.flush()
    })();
    drop(pipe);
    let status = ffmpeg.wait()?;
    if !status.success() {
        return Err(format!("FFmpeg exited with status {status}").into());
    }

    write_result?;
    tmp.persist(&output_path)?;

    println!(
        "wrote {} frames ({}x{} @ {} FPS) to {}",
        frame_count,
        width,
        height,
        fps,
        output_path.display()
    );
    Ok(())
}

fn print_usage() {
    eprintln!(
        "Usage:\n  cargo run --release --bin render_video -- <chart.json> <fps> <output.mp4>"
    );
}
