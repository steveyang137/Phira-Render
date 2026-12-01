use std::{fs, process::Command};

#[test]
fn streamed_frames_round_trip_to_png_and_invalid_fps_preserves_output() {
    let dir = tempfile::tempdir().unwrap();
    let chart = dir.path().join("chart.json");
    let output = dir.path().join("frames.json");
    fs::write(&chart, r#"{"META":{"duration":1},"judgeLineList":[{}]}"#).unwrap();
    let cli = env!("CARGO_BIN_EXE_phira-renderer");
    let render = |fps| {
        Command::new(cli)
            .arg("render")
            .arg(&chart)
            .arg(fps)
            .arg(&output)
            .output()
            .unwrap()
    };
    assert!(render("1").status.success());
    let json = fs::read(&output).unwrap();
    let frames: Vec<serde_json::Value> = serde_json::from_slice(&json).unwrap();
    assert_eq!(frames.len(), 2);
    assert_eq!(frames[1]["timestamp"], 1000);
    assert!(!render("0").status.success());
    assert_eq!(fs::read(&output).unwrap(), json);

    let png_dir = dir.path().join("pngs");
    let result = Command::new(env!("CARGO_BIN_EXE_json2png"))
        .arg(&output)
        .arg(&png_dir)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let png = image::open(png_dir.join("frame_000001_t000001000ms.png"))
        .unwrap()
        .into_luma8();
    assert_eq!(png.dimensions(), (640, 400));
    let expected = frames[1]["pixels"].as_array().unwrap();
    assert_eq!(png.as_raw().len(), expected.len());
    assert!(
        png.as_raw()
            .iter()
            .zip(expected)
            .all(|(&p, v)| Some(u64::from(p)) == v.as_u64().map(|n| n * 255))
    );
}
