use phira_renderer::{Chart, ChartFormat, Frame, NoteType, Renderer, TempoMap};
use std::path::PathBuf;

fn test_chart_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("test/chart-26795/chart-26795.pez")
}

#[test]
fn loads_the_bundled_rpe_pez() {
    let chart = Chart::load(test_chart_path()).expect("test PEZ should load");
    assert_eq!(chart.format, ChartFormat::Rpe);
    assert_eq!(chart.lines.len(), 24);
    assert_eq!(
        chart
            .lines
            .iter()
            .map(|line| line.notes.len())
            .sum::<usize>(),
        598
    );
    assert_eq!(chart.metadata.name.as_deref(), Some("私は雨"));
    assert_eq!(chart.metadata.rpe_version, Some(150));
    assert!((chart.beat_to_seconds(18.0) - 7.5).abs() < 1e-9);
    assert!(
        chart
            .lines
            .iter()
            .flat_map(|line| &line.notes)
            .any(|note| note.kind == NoteType::Hold)
    );
}

#[test]
fn renders_only_binary_pixels_at_requested_size() {
    let chart = Chart::load(test_chart_path()).expect("test PEZ should load");
    let renderer = Renderer::new(chart, 160, 200);
    let frame = renderer.render(7.5);
    assert_eq!((frame.width, frame.height), (160, 200));
    assert_eq!(frame.pixels.len(), 32_000);
    assert!(frame.pixels.iter().all(|pixel| matches!(pixel, 0 | 1)));
    assert!(frame.lit_pixels() > 0);
    assert_eq!(frame.packed_msb_first().len(), 4_000);
}

#[test]
fn renders_fake_note_effects_from_the_bundled_chart() {
    let chart = Chart::load(test_chart_path()).expect("test PEZ should load");
    let fake_note_count = chart
        .lines
        .iter()
        .flat_map(|line| &line.notes)
        .filter(|note| note.fake)
        .count();
    assert_eq!(fake_note_count, 16);

    let mut without_fake_notes = chart.clone();
    for line in &mut without_fake_notes.lines {
        line.notes.retain(|note| !note.fake);
    }
    let with_effects = Renderer::new(chart, 640, 400);
    let without_effects = Renderer::new(without_fake_notes, 640, 400);
    assert!(
        [5.0, 5.5, 6.0, 6.5].into_iter().any(|time| {
            with_effects.render(time).pixels != without_effects.render(time).pixels
        })
    );
}

#[test]
fn frame_iterator_uses_an_exclusive_end() {
    let chart = Chart::from_json(
        r#"{
            "META":{"offset":0},
            "BPMList":[{"bpm":120,"startTime":[0,0,1]}],
            "judgeLineList":[]
        }"#,
    )
    .unwrap();
    let renderer = Renderer::new(chart, 8, 8);
    let frames = renderer.frames(1.0, 2.0, 4.0).collect::<Vec<_>>();
    assert_eq!(frames.len(), 4);
    assert!(frames.iter().all(|frame| frame.pixels.len() == 64));
}

#[test]
fn tempo_map_handles_changes_in_bpm() {
    let tempo = TempoMap::new(vec![
        phira_renderer::BpmPoint::new(0.0, 120.0),
        phira_renderer::BpmPoint::new(4.0, 60.0),
    ]);
    assert!((tempo.beat_to_seconds(4.0) - 2.0).abs() < 1e-9);
    assert!((tempo.beat_to_seconds(6.0) - 4.0).abs() < 1e-9);
    assert!((tempo.seconds_to_beat(3.0) - 5.0).abs() < 1e-9);
}

#[test]
fn frame_packing_is_msb_first() {
    let mut frame = Frame::new(8, 1);
    frame.set(0, 0, true);
    frame.set(7, 0, true);
    assert_eq!(frame.packed_msb_first(), vec![0b1000_0001]);
}

#[test]
fn parses_native_pgr_json() {
    let chart = Chart::from_json(
        r#"{
            "formatVersion":3,
            "offset":0.0,
            "judgeLineList":[{
                "bpm":120,
                "judgeLineDisappearEvents":[{"startTime":0,"endTime":64,"start":1,"end":1}],
                "judgeLineRotateEvents":[],
                "judgeLineMoveEvents":[{"startTime":0,"endTime":64,"start":0.5,"end":0.5,"start2":0.5,"end2":0.5}],
                "speedEvents":[{"startTime":0,"endTime":64,"value":1}],
                "notesAbove":[{"type":1,"time":32,"positionX":0,"holdTime":0,"speed":1,"floorPosition":0}],
                "notesBelow":[]
            }]
        }"#,
    )
    .unwrap();
    assert_eq!(chart.format, ChartFormat::Pgr);
    assert_eq!(chart.lines[0].notes[0].kind, NoteType::Tap);
    assert!((chart.lines[0].notes[0].start_time - 0.5).abs() < 1e-9);
}

#[test]
fn parses_pec_text_chart() {
    let chart = Chart::from_pec(
        "0\n\
         bp 0 120\n\
         cv 0 0 5.85\n\
         cp 0 0 1024 700\n\
         cd 0 0 0\n\
         ca 0 0 255\n\
         n1 0 2 0 1 0\n\
         n2 0 4 6 0 1 0 # 1 & 1\n",
    )
    .unwrap();
    assert_eq!(chart.format, ChartFormat::Pec);
    assert_eq!(chart.lines.len(), 1);
    assert_eq!(chart.lines[0].notes.len(), 2);
    assert_eq!(chart.lines[0].notes[1].kind, NoteType::Hold);
    assert!((chart.lines[0].notes[0].start_time - 1.0).abs() < 1e-9);
    assert!((chart.lines[0].notes[1].end_time - 3.0).abs() < 1e-9);
    assert!((chart.metadata.offset + 0.15).abs() < 1e-9);
}
