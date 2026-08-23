use phira_renderer::{Chart, Renderer};
use std::{env, error::Error, fs, path::PathBuf};

fn main() -> Result<(), Box<dyn Error>> {
    let mut arguments = env::args_os().skip(1);
    let chart_path = arguments
        .next()
        .map(PathBuf::from)
        .ok_or("usage: render_pgm <chart> <time> <output.pgm> [width] [height]")?;
    let time = arguments
        .next()
        .ok_or("missing time")?
        .to_string_lossy()
        .parse::<f64>()?;
    let output_path = arguments
        .next()
        .map(PathBuf::from)
        .ok_or("missing output")?;
    let width = parse_dimension(arguments.next(), 160)?;
    let height = parse_dimension(arguments.next(), 200)?;

    let frame = Renderer::new(Chart::load(chart_path)?, width, height).render(time);
    let mut pgm = format!("P5\n{} {}\n255\n", frame.width, frame.height).into_bytes();
    pgm.extend(
        frame
            .pixels
            .iter()
            .map(|pixel| if *pixel == 0 { 0 } else { 255 }),
    );
    fs::write(output_path, pgm)?;
    Ok(())
}

fn parse_dimension(
    value: Option<std::ffi::OsString>,
    default: usize,
) -> Result<usize, Box<dyn Error>> {
    value.map_or(Ok(default), |value| {
        Ok(value.to_string_lossy().parse::<usize>()?)
    })
}
