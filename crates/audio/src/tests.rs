use std::collections::HashMap;
use std::sync::Arc;

use bayleaf_core::StableId;
use bayleaf_core::math::DVec3;

use super::{AreaEffect, Audio, Clip, Duck, Echo, Effects, Filter, GroupSpec, Listener, MAX_VOICES, Mixer, Place, Start, area_weight};

/// A mono 16-bit WAV file of `seconds` at `rate`, every sample at half of full scale.
fn wav(rate: u32, seconds: f64) -> Vec<u8> {
    let frames = (f64::from(rate) * seconds) as u32;
    let data = frames * 2;
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + data).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&rate.to_le_bytes());
    bytes.extend_from_slice(&(rate * 2).to_le_bytes());
    bytes.extend_from_slice(&2u16.to_le_bytes());
    bytes.extend_from_slice(&16u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data.to_le_bytes());
    for _ in 0..frames {
        bytes.extend_from_slice(&16_384i16.to_le_bytes());
    }
    bytes
}

fn clip(rate: u32, seconds: f64) -> Arc<Clip> {
    Arc::new(Clip::decode(&wav(8_000, seconds), "wav", rate).unwrap())
}

fn mixed(mixer: &mut Mixer, frames: usize) -> (Vec<f32>, Vec<f32>) {
    let (mut left, mut right) = (vec![0.0; frames], vec![0.0; frames]);
    mixer.mix(&mut left, &mut right);
    (left, right)
}

#[test]
fn a_clip_decodes_to_stereo_at_the_mixers_rate() {
    let at_twice = clip(16_000, 0.5);
    let frames = at_twice.frames() as f64;
    assert!((frames - 8_000.0).abs() < 50.0, "half a second at 16 kHz: {frames} frames");
    assert!(Clip::decode(b"not a sound", "wav", 16_000).is_err(), "a broken file is an error, not a panic");
}

#[test]
fn voices_play_to_their_end_or_loop_and_stop_on_request() {
    let mut mixer = Mixer::default();
    let short = clip(8_000, 0.1);
    let once = mixer.play(Arc::clone(&short), "once.wav", None, 1.0, false, None).unwrap();
    let (left, right) = mixed(&mut mixer, 400);
    assert!(left[100] > 0.4 && right[100] > 0.4, "a centred voice is heard on both sides");
    mixed(&mut mixer, 1_000);
    assert!(mixer.voices().iter().all(|v| v.id != once), "it ended after its 800 frames");

    let owner = StableId::from_u128(7);
    mixer.play(Arc::clone(&short), "loop.wav", Some(owner), 1.0, true, None).unwrap();
    let (left, _) = mixed(&mut mixer, 2_000);
    assert!(left[1_900] > 0.4, "a looping voice starts over");
    assert_eq!(mixer.stop(Some(owner), None), 1, "stopping its object stops it");
    assert!(mixer.voices().is_empty());

    for _ in 0..MAX_VOICES {
        mixer.play(Arc::clone(&short), "many.wav", None, 0.1, true, None).unwrap();
    }
    assert!(mixer.play(short, "too many.wav", None, 0.1, true, None).is_none(), "at most {MAX_VOICES} voices");
}

#[test]
fn spatial_voices_pan_to_their_side_and_fade_out_at_their_range() {
    let mut mixer = Mixer::default();
    let tone = clip(8_000, 1.0);
    let owner = StableId::from_u128(7);
    mixer.play(tone, "near.wav", Some(owner), 1.0, true, Some(Place { at: DVec3::new(1.0, 0.0, 0.0), range: 10.0 })).unwrap();
    let (left, right) = mixed(&mut mixer, 100);
    assert!(right[50] > left[50] * 2.0, "a sound to the right is louder on the right: {} and {}", left[50], right[50]);
    // The object walks away, past its range.
    let places: HashMap<StableId, DVec3> = [(owner, DVec3::new(0.0, 0.0, 20.0))].into();
    mixer.place(Listener::default(), &places, |_| false);
    let (left, right) = mixed(&mut mixer, 100);
    assert!(left[50].abs() < 1e-6 && right[50].abs() < 1e-6, "beyond its range it is silent");
    // And then it is gone.
    mixer.place(Listener::default(), &places, |id| id == owner);
    assert!(mixer.voices().is_empty(), "a gone object's voice stops");
}

#[test]
fn silent_audio_reads_clips_once_and_keeps_time() {
    let dir = std::env::temp_dir().join(format!("bayleaf-audio-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("beep.wav");
    std::fs::write(&file, wav(8_000, 0.25)).unwrap();
    let mut audio = Audio::silent(8_000);
    let beep = audio.clip(&file).unwrap();
    assert!(Arc::ptr_eq(&beep, &audio.clip(&file).unwrap()), "read once");
    assert!(audio.clip(&dir.join("notes.txt")).is_err(), "only sound files");
    audio.with(|mixer| mixer.play(beep, "beep.wav", None, 1.0, false, None));
    audio.advance(0.1);
    assert_eq!(audio.with(|m| m.voices().len()), 1, "still playing after 0.1 s");
    audio.advance(0.2);
    assert_eq!(audio.with(|m| m.voices().len()), 0, "done after its quarter second");
    std::fs::remove_dir_all(&dir).ok();
}

/// Over its budget, the clips no sound plays go, asked for longest ago first; one playing stays.
#[test]
fn trimming_lets_go_of_clips_not_playing_oldest_first_and_keeps_a_playing_one() {
    let dir = std::env::temp_dir().join(format!("bayleaf-audio-trim-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let files: Vec<_> = ["a", "b", "c"].iter().map(|n| dir.join(format!("{n}.wav"))).collect();
    for file in &files {
        std::fs::write(file, wav(8_000, 0.25)).unwrap();
    }
    let mut audio = Audio::silent(8_000);
    let playing = audio.clip(&files[0]).unwrap();
    audio.with(|mixer| mixer.play(playing, "a.wav", None, 1.0, true, None));
    let one = audio.clip(&files[1]).unwrap().bytes();
    audio.clip(&files[2]).unwrap();
    assert_eq!(audio.trim(0), 0, "no budget, all files there: all stay");
    assert_eq!(audio.trim(one), 2, "down to one clip's bytes, but the playing clip stays");
    let kept: Vec<_> = audio.kept().into_iter().map(|(path, _)| path).collect();
    assert_eq!(kept, vec![files[0].clone()], "the one playing");
    audio.with(|mixer| mixer.stop_all());
    std::fs::remove_file(&files[0]).unwrap();
    assert_eq!(audio.trim(0), 1, "its file gone and no longer playing, it goes whatever the budget");
    std::fs::remove_dir_all(&dir).ok();
}

/// A sound read once before its file got a stand-in (a sound in the language the game plays in)
/// plays the stand-in from then on, loaded whole or streamed, and the file again once the stand-in
/// is taken away.
#[test]
fn a_sound_with_a_stand_in_plays_the_stand_in_from_when_it_is_given() {
    let dir = std::env::temp_dir().join(format!("bayleaf-audio-stand-in-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (file, polish) = (dir.join("hello.wav"), dir.join("hello.pl.wav"));
    std::fs::write(&file, wav(8_000, 0.25)).unwrap();
    std::fs::write(&polish, wav(8_000, 0.5)).unwrap();
    let mut audio = Audio::silent(8_000);
    let english = audio.clip(&file).unwrap();
    bayleaf_core::files::set_stand_ins(&dir, [(file.clone(), polish.clone())].into_iter().collect());
    let spoken = audio.clip(&file).unwrap();
    assert!(spoken.frames() > english.frames() * 3 / 2, "the stand-in's half second, not the file's quarter");
    let super::Sound::Streamed(streamed) = audio.sound(&file, true).unwrap() else { panic!("a WAV file streams") };
    assert_eq!(streamed.path, polish, "a streamed sound reads the stand-in as it plays");
    bayleaf_core::files::set_stand_ins(&dir, std::collections::BTreeMap::new());
    assert!(Arc::ptr_eq(&english, &audio.clip(&file).unwrap()), "the file itself again, still read once");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_flac_file_decodes_like_any_other_clip() {
    use craft_audio::flac::{Encoder, EncoderConfig, STREAMINFO_OFFSET};
    // Half a second of a mono tone at 16 kHz, 16 bits.
    let tone: Vec<i32> = (0..8_000).map(|i| ((f64::from(i) * 0.05).sin() * 16_000.0) as i32).collect();
    let mut encoder = Encoder::new(EncoderConfig::new(16_000, 1, 16)).unwrap();
    let mut file = encoder.header(&[]);
    file.extend(encoder.encode(&[&tone]).unwrap());
    file.extend(encoder.finish());
    let at = STREAMINFO_OFFSET as usize;
    file[at..at + 34].copy_from_slice(&encoder.streaminfo());
    let decoded = Clip::decode(&file, "flac", 16_000).unwrap();
    assert!(decoded.frames().abs_diff(8_000) < 50, "half a second: {} frames", decoded.frames());
    let loudest = decoded.left.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    assert!(loudest > 0.4 && loudest <= 1.0, "16-bit samples come out between -1 and 1: {loudest}");
    assert!(Clip::decode(&file[..20], "flac", 16_000).is_err(), "a cut file is an error");
    let path = std::env::temp_dir().join(format!("bayleaf-audio-flac-{}.flac", std::process::id()));
    std::fs::write(&path, &file).unwrap();
    assert!(super::can_stream(&path).is_ok(), "FLAC can also be played as it is read");
    std::fs::remove_file(&path).ok();
}

/// Mixes `mixer` a block at a time until its voices are done or `seconds` of sound have been
/// asked for; returns the frames that had sound, giving the streaming thread time to keep up.
fn mix_until_quiet(mixer: &mut Mixer, seconds: f64, rate: u32) -> usize {
    let mut heard = 0;
    let blocks = (seconds * f64::from(rate) / 1024.0).ceil() as usize;
    for _ in 0..blocks {
        if mixer.voices().is_empty() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
        let (left, _) = mixed(mixer, 1024);
        heard += left.iter().filter(|v| v.abs() > 0.01).count();
    }
    heard
}

#[test]
fn a_streamed_sound_plays_from_its_file_to_its_end_or_on_in_a_loop() {
    let dir = std::env::temp_dir().join(format!("bayleaf-audio-stream-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("long.wav");
    std::fs::write(&path, wav(8_000, 1.0)).unwrap();
    let sound = super::Sound::Streamed(Arc::new(super::can_stream(&path).unwrap()));

    let mut mixer = Mixer::at_rate(16_000);
    mixer.play_sound(&sound, "long.wav", None, start(false)).unwrap().unwrap();
    let heard = mix_until_quiet(&mut mixer, 3.0, 16_000);
    assert!(mixer.voices().is_empty(), "it ends with its file");
    assert!(heard.abs_diff(16_000) < 400, "a second of sound at the output's rate: {heard} frames");

    mixer.play_sound(&sound, "long.wav", None, start(true)).unwrap().unwrap();
    let looped = mix_until_quiet(&mut mixer, 2.5, 16_000);
    assert_eq!(mixer.voices().len(), 1, "a looping stream goes on");
    assert!(looped > 30_000, "past its own length: {looped} frames");
    assert_eq!(mixer.stop(None, Some(mixer.voices()[0].id)), 1);

    std::fs::write(dir.join("broken.wav"), b"not a sound").unwrap();
    assert!(super::can_stream(&dir.join("broken.wav")).is_err());
    std::fs::remove_dir_all(&dir).ok();
}

/// A full-volume start in the master group, everywhere the same.
fn start(looping: bool) -> Start<'static> {
    Start { volume: 1.0, looping, place: None, group: "Master" }
}

/// A clip of `samples` on both sides.
fn signal(samples: Vec<f32>) -> Arc<Clip> {
    Arc::new(Clip { left: samples.clone(), right: samples })
}

/// A clip that holds `level` for `frames` frames.
fn level(level: f32, frames: usize) -> Arc<Clip> {
    signal(vec![level; frames])
}

/// Plays `clip` once (or looping) in `group`.
fn play_in(mixer: &mut Mixer, clip: &Arc<Clip>, group: &str, looping: bool) -> u64 {
    let sound = super::Sound::Loaded(Arc::clone(clip));
    mixer.play_sound(&sound, "test", None, Start { volume: 1.0, looping, place: None, group }).unwrap().unwrap()
}

#[test]
fn a_groups_volume_is_its_own_times_its_parents_and_mute_silences_it() {
    let mut groups = super::default_groups();
    groups[0].volume = 0.5;
    groups[1].volume = 0.5;
    groups.push(GroupSpec::plain("Footsteps", "Effects"));
    groups[2].volume = 0.8;
    let mut mixer = Mixer::at_rate(8_000);
    mixer.set_groups(groups);
    let clip = level(0.5, 8_000);
    play_in(&mut mixer, &clip, "Music", true);
    let (music, _) = mixed(&mut mixer, 100);
    assert!((music[50] - 0.5 * 0.5 * 0.5).abs() < 1e-4, "Music at half in a master at half: a quarter, {}", music[50]);
    mixer.stop_all();

    play_in(&mut mixer, &clip, "Footsteps", true);
    let (steps, _) = mixed(&mut mixer, 100);
    assert!(steps[50] < 0.5 * 0.5 && steps[50] > music[50], "a group inside Effects inside Master takes both their volumes: {}", steps[50]);
    mixer.stop_all();

    play_in(&mut mixer, &clip, "No Such Group", true);
    let (unknown, _) = mixed(&mut mixer, 100);
    assert!((unknown[50] - 0.25).abs() < 1e-4, "a group that does not exist plays into the master: {}", unknown[50]);
    mixer.stop_all();

    let mut muted = super::default_groups();
    muted[1].muted = true;
    mixer.set_groups(muted);
    play_in(&mut mixer, &clip, "Music", true);
    play_in(&mut mixer, &clip, "Effects", true);
    // New settings ramp in over a block too.
    let _ = mixed(&mut mixer, 100);
    let (both, _) = mixed(&mut mixer, 100);
    assert!((both[50] - 0.5).abs() < 1e-4, "muted Music is silent while Effects plays on: {}", both[50]);

    // A game's settings turn a group down while it plays: the change ramps over a block, not at
    // once, and then holds.
    assert!(mixer.set_group_volume("Effects", 0.2));
    assert!(!mixer.set_group_volume("Nothing", 0.2), "only groups that exist");
    let (ramp, _) = mixed(&mut mixer, 100);
    assert!(ramp[0] > ramp[99] && ramp[0] < 0.5, "it ramps down over the block: {} to {}", ramp[0], ramp[99]);
    let (after, _) = mixed(&mut mixer, 100);
    assert!((after[50] - 0.1).abs() < 1e-4, "and then holds at the new volume: {}", after[50]);
    assert_eq!(mixer.group_volume("Effects"), Some(0.2));
    let heard = mixer.group_levels().into_iter().find(|(name, _, _)| name == "Music").map(|(_, _, heard)| heard);
    assert_eq!(heard, Some(0.0), "a muted group is heard at nothing");
}

#[test]
fn groups_that_loop_into_themselves_play_into_the_master() {
    let mut groups = super::default_groups();
    groups.push(GroupSpec::plain("A", "B"));
    groups.push(GroupSpec::plain("B", "A"));
    let mut mixer = Mixer::at_rate(8_000);
    mixer.set_groups(groups);
    play_in(&mut mixer, &level(0.5, 800), "A", true);
    let (out, _) = mixed(&mut mixer, 100);
    assert!((out[50] - 0.5).abs() < 1e-4, "the loop is broken and the sound still comes out: {}", out[50]);
}

/// The level of a mono 0.5 signal heard in Music over `frames`, sampled every `every` frames.
fn music_levels(mixer: &mut Mixer, frames: usize, every: usize) -> Vec<f32> {
    let (out, _) = mixed(mixer, frames);
    out.iter().step_by(every).map(|v| v / 0.5).collect()
}

#[test]
fn a_voice_ducks_music_with_its_attack_and_lets_it_back_with_its_release() {
    let rate = 8_000;
    let mut groups = super::default_groups();
    groups[3].duck = Some(Duck { group: "Music".to_owned(), amount: 0.6, attack: 0.1, release: 0.2 });
    let mut mixer = Mixer::at_rate(rate);
    mixer.set_groups(groups);
    let music = level(0.5, 8_000);
    play_in(&mut mixer, &music, "Music", true);
    let before = music_levels(&mut mixer, 400, 100);
    assert!(before.iter().all(|v| (v - 1.0).abs() < 1e-4), "nothing ducks it yet: {before:?}");

    // A line of 0.4 s, silent itself so only the music is measured.
    play_in(&mut mixer, &level(0.0, 3_200), "Voices", false);
    let attack = music_levels(&mut mixer, 800, 100);
    assert!(attack.windows(2).all(|w| w[1] < w[0]), "the music goes down through the attack: {attack:?}");
    assert!(attack[0] > 0.9, "starting from where it was: {attack:?}");
    let held = music_levels(&mut mixer, 1_600, 400);
    assert!(held.iter().all(|v| (v - 0.4).abs() < 1e-3), "after the attack it holds lowered by the amount: {held:?}");
    // The line ends; the music comes back over the release, which is longer than the attack.
    let _ = mixed(&mut mixer, 800);
    let release = music_levels(&mut mixer, 1_600, 200);
    assert!(release.windows(2).all(|w| w[1] >= w[0]), "it comes back up: {release:?}");
    assert!(release[0] < 0.6 && release[3] < 1.0, "not at once, but over the release: {release:?}");
    let after = music_levels(&mut mixer, 400, 100);
    assert!(after.iter().all(|v| (v - 1.0).abs() < 1e-4), "and is back where it was: {after:?}");
}

/// The root mean square of `samples`.
fn rms(samples: &[f32]) -> f32 {
    (samples.iter().map(|v| v * v).sum::<f32>() / samples.len().max(1) as f32).sqrt()
}

/// How loud a sine at `hz` comes out of the Effects group with `effects`, as a share of how it
/// went in.
fn passed(hz: f32, effects: Effects) -> f32 {
    let rate = 16_000;
    let tone: Vec<f32> = (0..rate).map(|i| (i as f32 * hz * std::f32::consts::TAU / rate as f32).sin() * 0.5).collect();
    let mut groups = super::default_groups();
    groups[2].effects = effects;
    let mut mixer = Mixer::at_rate(rate as u32);
    mixer.set_groups(groups);
    play_in(&mut mixer, &signal(tone.clone()), "Effects", false);
    let (out, _) = mixed(&mut mixer, rate);
    // Past the filter's first moments.
    rms(&out[4_000..]) / rms(&tone[4_000..])
}

#[test]
fn a_low_pass_keeps_low_sounds_and_a_high_pass_high_ones() {
    let low_pass = Effects { low_pass: Filter { on: true, cutoff: 400.0 }, ..Effects::default() };
    let high_pass = Effects { high_pass: Filter { on: true, cutoff: 2_000.0 }, ..Effects::default() };
    assert!((passed(4_000.0, Effects::default()) - 1.0).abs() < 0.01, "with no effects a tone comes out as it went in");
    assert!(passed(100.0, low_pass) > 0.9, "a low-pass lets a deep tone through");
    assert!(passed(4_000.0, low_pass) < 0.05, "and all but stops a high one");
    assert!(passed(6_000.0, high_pass) > 0.9, "a high-pass lets a high tone through");
    assert!(passed(100.0, high_pass) < 0.05, "and all but stops a deep one");
}

#[test]
fn an_echo_repeats_the_sound_after_its_delay_each_time_quieter() {
    let rate = 8_000;
    let mut groups = super::default_groups();
    groups[2].effects.echo = Echo { on: true, delay: 0.1, feedback: 0.5, mix: 0.5 };
    let mut mixer = Mixer::at_rate(rate);
    mixer.set_groups(groups);
    let mut click = vec![0.0; 4_000];
    click[0] = 1.0;
    play_in(&mut mixer, &signal(click), "Effects", false);
    let (out, _) = mixed(&mut mixer, 4_000);
    let delay = 800;
    assert!((out[0] - 1.0).abs() < 1e-6, "the click itself");
    assert!(out[1..delay].iter().all(|v| v.abs() < 1e-6), "then nothing until the delay");
    assert!(out[delay] > 0.1 && out[delay] < out[0], "a quieter copy after the delay: {}", out[delay]);
    assert!(out[2 * delay] > 0.0 && out[2 * delay] < out[delay], "and a quieter one again after twice the delay: {}", out[2 * delay]);
}

#[test]
fn an_area_counts_fully_inside_and_fades_out_beyond_its_sides() {
    let half = [5.0, 2.0, 5.0];
    assert_eq!(area_weight([0.0, 0.0, 0.0], half, 2.0), 1.0, "inside");
    assert_eq!(area_weight([4.9, 1.9, -4.9], half, 2.0), 1.0, "all of the inside");
    assert_eq!(area_weight([8.0, 0.0, 0.0], half, 2.0), 0.0, "beyond the fade");
    let near = area_weight([5.5, 0.0, 0.0], half, 2.0);
    let far = area_weight([6.5, 0.0, 0.0], half, 2.0);
    assert!(near > far && far > 0.0 && near < 1.0, "it fades away from a side: {near} then {far}");
    assert!(area_weight([5.5, 2.5, 0.0], half, 2.0) < near, "past a corner it is farther than past one side");
    assert_eq!(area_weight([5.5, 0.0, 0.0], half, 0.0), 0.0, "with no fade it ends at its sides");
    assert_eq!(area_weight([f64::NAN, 0.0, 0.0], half, 2.0), 0.0, "a point that is not a number is not inside");

    // A cave: everything in Effects lower and muffled, blended at its edge.
    let cave = AreaEffect { group: "Effects".to_owned(), volume: 0.5, effects: Effects { low_pass: Filter { on: true, cutoff: 500.0 }, ..Effects::default() } };
    let own = Effects::default();
    let (half_volume, half) = super::groups::blend(1.0, &own, &cave, 0.5);
    let (full_volume, full) = super::groups::blend(1.0, &own, &cave, 1.0);
    assert!(half_volume < 1.0 && half_volume > full_volume, "halfway in it is between: {half_volume}");
    assert!(half.low_pass.on && half.low_pass.cutoff < super::groups::OPEN_LOW_PASS && half.low_pass.cutoff > full.low_pass.cutoff);
    assert_eq!(full.low_pass.cutoff, 500.0, "fully in, the area's own cutoff");
    let (none_volume, none) = super::groups::blend(1.0, &own, &cave, 0.0);
    assert_eq!((none_volume, none), (1.0, own), "outside it changes nothing");

    let mut mixer = Mixer::at_rate(8_000);
    play_in(&mut mixer, &level(0.5, 800), "Effects", true);
    mixer.set_areas(&[(cave.clone(), 1.0)]);
    let heard = |mixer: &Mixer, name: &str| mixer.group_levels().into_iter().find(|(n, _, _)| n == name).map_or(0.0, |(_, _, l)| l);
    assert_eq!(heard(&mixer, "Effects"), 0.5, "inside the cave Effects is at its volume");
    assert_eq!(heard(&mixer, "Music"), 1.0, "and other groups are not changed");
    mixer.set_areas(&[]);
    assert_eq!(heard(&mixer, "Effects"), 1.0, "leaving it gives the group back");
}

/// Every block a reader gives, joined, one `Vec` per channel.
fn read_all(mut reader: super::stream::Reader) -> Vec<Vec<f32>> {
    let mut all: Vec<Vec<f32>> = Vec::new();
    while let Some(block) = reader.next_block().unwrap() {
        all.resize(block.len(), Vec::new());
        for (to, from) in all.iter_mut().zip(block) {
            to.extend(from);
        }
    }
    all
}

#[test]
fn ogg_vorbis_and_flac_read_as_they_play_give_the_same_samples_as_a_whole_decode() {
    // Half a second of two tones on two sides, at 22.05 kHz.
    let rate = 22_050;
    let tone = |hz: f64| (0..rate / 2).map(|i| (f64::from(i) * hz * std::f64::consts::TAU / f64::from(rate)).sin() * 0.4).collect::<Vec<f64>>();
    let (left, right) = (tone(440.0), tone(660.0));

    let buffer =
        craft_audio::AudioBuffer { sample_rate: rate, channels: vec![left.iter().map(|v| *v as f32).collect(), right.iter().map(|v| *v as f32).collect()] };
    let ogg = craft_audio::encode_ogg_vorbis(&buffer, &craft_audio::OggVorbisOptions::default()).unwrap();
    let whole = craft_audio::vorbis::decoder::decode_ogg(&ogg).unwrap();
    let reader = super::stream::open_bytes(super::formats::Bytes::Memory(ogg.clone()), "ogg").unwrap();
    assert!(matches!(reader, super::stream::Reader::Vorbis(_)), "Ogg Vorbis has its own reader");
    let read = read_all(reader);
    assert_eq!(read, whole.channels, "read packet by packet, Ogg Vorbis gives the samples of the whole decode");

    use craft_audio::flac::{Encoder, EncoderConfig, STREAMINFO_OFFSET};
    let whole_numbers = |v: &[f64]| v.iter().map(|s| (s * 32_000.0) as i32).collect::<Vec<i32>>();
    let mut encoder = Encoder::new(EncoderConfig::new(rate, 2, 16)).unwrap();
    let mut flac = encoder.header(&[]);
    flac.extend(encoder.encode(&[&whole_numbers(&left), &whole_numbers(&right)]).unwrap());
    flac.extend(encoder.finish());
    let at = STREAMINFO_OFFSET as usize;
    flac[at..at + 34].copy_from_slice(&encoder.streaminfo());
    let whole = Clip::decode(&flac, "flac", rate).unwrap();
    let read = read_all(super::stream::open_bytes(super::formats::Bytes::Memory(flac.clone()), "flac").unwrap());
    assert_eq!(read, vec![whole.left.clone(), whole.right.clone()], "read frame by frame, FLAC gives the samples of the whole decode");
    assert!(read[0].len() > 10_000, "and all of them: {}", read[0].len());

    // From a file, through the mixer's thread, to its end.
    let path = std::env::temp_dir().join(format!("bayleaf-audio-stream-flac-{}.flac", std::process::id()));
    std::fs::write(&path, &flac).unwrap();
    let sound = super::Sound::Streamed(Arc::new(super::can_stream(&path).unwrap()));
    let mut mixer = Mixer::at_rate(rate);
    mixer.play_sound(&sound, "tone.flac", None, start(false)).unwrap().unwrap();
    let heard = mix_until_quiet(&mut mixer, 3.0, rate);
    assert!(mixer.voices().is_empty(), "it ends with its file");
    assert!(heard > 8_000, "most of the half second has sound: {heard} frames");
    std::fs::remove_file(&path).ok();

    // A cut file ends early or says what is wrong; it never panics.
    for cut in [10, 45, 60, flac.len() / 2] {
        if let Ok(reader) = super::stream::open_bytes(super::formats::Bytes::Memory(flac[..cut].to_vec()), "flac") {
            let frames = read_all_checked(reader).unwrap_or(0);
            assert!(frames < read[0].len(), "a file cut at {cut} bytes gives less");
        }
    }
    assert!(super::stream::open_bytes(super::formats::Bytes::Memory(b"OggS but not really".to_vec()), "ogg").is_err());
}

/// Reads every block, stopping at the first error.
fn read_all_checked(mut reader: super::stream::Reader) -> Result<usize, String> {
    let mut frames = 0;
    while let Some(block) = reader.next_block()? {
        frames += block.first().map_or(0, Vec::len);
    }
    Ok(frames)
}
