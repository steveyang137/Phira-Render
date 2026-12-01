use phira_renderer::{Chart, Renderer};
use std::{
    env,
    error::Error,
    io::{self, Write},
    path::PathBuf,
};

fn main() -> Result<(), Box<dyn Error>> {
    let mut arguments = env::args_os().skip(1);
    let chart_path = arguments
        .next()
        .map(PathBuf::from)
        .ok_or("usage: render_raw <chart> <duration> [fps] [width] [height]")?;
    let duration = parse_number(arguments.next(), "duration", None)?;
    let fps = parse_number(arguments.next(), "fps", Some(60.0))?;
    let width = parse_number(arguments.next(), "width", Some(160.0))? as usize;
    let height = parse_number(arguments.next(), "height", Some(200.0))? as usize;

    let renderer = Renderer::try_new(Chart::load(chart_path)?, width, height)?;
    let stdout = io::stdout();
    let mut output = stdout.lock();
    for mut frame in renderer.frames(0.0, duration, fps) {
        for pixel in &mut frame.pixels {
            *pixel *= 255;
        }
        output.write_all(&frame.pixels)?;
    }
    Ok(())
}

fn parse_number(
    value: Option<std::ffi::OsString>,
    name: &'static str,
    default: Option<f64>,
) -> Result<f64, Box<dyn Error>> {
    match value {
        Some(value) => Ok(value.to_string_lossy().parse::<f64>()?),
        None => default.ok_or_else(|| format!("missing {name}").into()),
    }
}
