use std::{
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};

use anyhow::{Context, bail};
use serde::Deserialize;
use thiserror::Error;
use tokio::process::Command;

use crate::config::{SegmentFormat, TranscodingConfig, TranscodingProfile};

/// Exit code of ffprobe for input it cannot read.
const FFPROBE_INVALID_INPUT: i32 = 1;

#[derive(Clone, Debug)]
pub struct MediaProbe {
    pub duration_ms: Option<i64>,
    /// Index of the stream that carries the picture.
    pub video_index: Option<u32>,
    /// Displayed size, after rotation and pixel aspect ratio.
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub video_codec: Option<String>,
    pub audio_codec: Option<String>,
}

#[derive(Clone, Debug)]
pub struct GeneratedVariant {
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub bandwidth_bps: u64,
    pub codecs: String,
    pub playlist_path: PathBuf,
}

#[derive(Debug, Deserialize)]
struct ProbeDocument {
    streams: Vec<ProbeStream>,
    format: Option<ProbeFormat>,
}

#[derive(Debug, Deserialize)]
struct ProbeStream {
    index: Option<u32>,
    codec_type: Option<String>,
    codec_name: Option<String>,
    width: Option<u32>,
    height: Option<u32>,
    sample_aspect_ratio: Option<String>,
    #[serde(default)]
    disposition: ProbeDisposition,
    #[serde(default)]
    side_data_list: Vec<ProbeSideData>,
}

#[derive(Debug, Default, Deserialize)]
struct ProbeDisposition {
    #[serde(default)]
    attached_pic: u8,
}

#[derive(Debug, Deserialize)]
struct ProbeSideData {
    rotation: Option<f64>,
}

impl ProbeStream {
    fn is(&self, codec_type: &str) -> bool {
        self.codec_type.as_deref() == Some(codec_type)
    }

    /// Size at which the stream is shown. Phones store portrait video as
    /// rotated landscape frames, and some formats use non-square pixels.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss
    )]
    fn display_size(&self) -> Option<(u32, u32)> {
        let (width, height) = (self.width?, self.height?);
        let aspect = self
            .sample_aspect_ratio
            .as_deref()
            .and_then(|value| value.split_once(':'))
            .and_then(|(x, y)| Some((x.parse::<f64>().ok()?, y.parse::<f64>().ok()?)))
            .filter(|(x, y)| *x > 0.0 && *y > 0.0)
            .map_or(1.0, |(x, y)| x / y);
        let width = (f64::from(width) * aspect).round() as u32;
        let quarter_turns = self
            .side_data_list
            .iter()
            .find_map(|data| data.rotation)
            .map_or(0, |degrees| (degrees / 90.0).round() as i64);
        Some(if quarter_turns % 2 == 0 {
            (width, height)
        } else {
            (height, width)
        })
    }
}

#[derive(Debug, Deserialize)]
struct ProbeFormat {
    duration: Option<String>,
}

/// The uploaded file itself is unusable, so running the job again cannot help.
#[derive(Debug, Error)]
pub enum InvalidSource {
    #[error("the file is damaged or is not a supported video: {0}")]
    Unreadable(String),
    #[error("the file contains no video stream")]
    NoVideo,
    #[error("the video has no valid dimensions")]
    NoDimensions,
}

pub async fn probe(path: &Path, config: &TranscodingConfig) -> anyhow::Result<MediaProbe> {
    // A storage failure is reported as such and not as a damaged file.
    tokio::fs::File::open(path)
        .await
        .context("open the source file")?;
    let mut command = Command::new(&config.ffprobe_path);
    command
        .arg("-v")
        .arg("error")
        .arg("-show_streams")
        .arg("-show_format")
        .arg("-of")
        .arg("json")
        .arg(path);
    let output = execute(&mut command, config.command_timeout_seconds)
        .await
        .context("run ffprobe")?;
    if output.status.code() == Some(FFPROBE_INVALID_INPUT) {
        // The last line names the reason, prefixed with the path.
        let details = String::from_utf8_lossy(&output.stderr);
        let reason = details.trim().lines().last().unwrap_or_default();
        let reason = reason
            .strip_prefix(&format!("{}: ", path.display()))
            .unwrap_or(reason);
        return Err(InvalidSource::Unreadable(reason.to_owned()).into());
    }
    ensure_success(&output).context("run ffprobe")?;
    let document: ProbeDocument =
        serde_json::from_slice(&output.stdout).context("parse ffprobe JSON")?;
    let video = document
        .streams
        .iter()
        // Audio files embed their cover art as a video stream.
        .find(|stream| stream.is("video") && stream.disposition.attached_pic == 0);
    let audio = document.streams.iter().find(|stream| stream.is("audio"));
    let size = video.and_then(ProbeStream::display_size);
    let duration_ms = document
        .format
        .and_then(|format| format.duration)
        .and_then(|duration| duration.parse::<f64>().ok())
        .filter(|duration| duration.is_finite() && *duration >= 0.0)
        .map(|duration| (duration * 1000.0).round() as i64);
    Ok(MediaProbe {
        duration_ms,
        video_index: video.and_then(|stream| stream.index),
        width: size.map(|(width, _)| width),
        height: size.map(|(_, height)| height),
        video_codec: video.and_then(|stream| stream.codec_name.clone()),
        audio_codec: audio.and_then(|stream| stream.codec_name.clone()),
    })
}

pub async fn generate_hls(
    source: &Path,
    staging_root: &Path,
    probe: &MediaProbe,
    config: &TranscodingConfig,
) -> anyhow::Result<Vec<GeneratedVariant>> {
    let (Some(video_index), Some(source_width), Some(source_height)) =
        (probe.video_index, probe.width, probe.height)
    else {
        return Err(InvalidSource::NoVideo.into());
    };
    if source_width == 0 || source_height == 0 {
        return Err(InvalidSource::NoDimensions.into());
    }
    let profiles = select_profiles(
        &config.profiles,
        source_width.min(source_height),
        config.allow_upscale,
    );
    tokio::fs::create_dir_all(staging_root).await?;
    let mut variants = Vec::with_capacity(profiles.len());
    for profile in profiles {
        let (width, height) = scaled_dimensions(
            source_width,
            source_height,
            profile.maximum_height,
            config.allow_upscale,
        );
        let directory = staging_root.join(&profile.name);
        tokio::fs::create_dir_all(&directory).await?;
        let playlist_path = directory.join(&config.variant_playlist_filename);
        transcode_profile(
            Input {
                source,
                video_index,
            },
            &directory,
            &playlist_path,
            profile,
            (width, height),
            config,
        )
        .await?;
        variants.push(GeneratedVariant {
            name: profile.name.clone(),
            width,
            height,
            bandwidth_bps: (u64::from(profile.maximum_video_bitrate_kbps)
                + if probe.audio_codec.is_some() {
                    u64::from(profile.audio_bitrate_kbps)
                } else {
                    0
                })
            .saturating_mul(1000),
            codecs: if probe.audio_codec.is_some() {
                format!("{},{}", profile.hls_video_codec, profile.hls_audio_codec)
            } else {
                profile.hls_video_codec.clone()
            },
            playlist_path,
        });
    }
    write_master_playlist(staging_root, &variants, config).await?;
    Ok(variants)
}

#[derive(Clone, Copy)]
struct Input<'a> {
    source: &'a Path,
    video_index: u32,
}

/// Chooses the renditions for a source. `source_size` is its shorter side, so
/// portrait and landscape video get the same quality ladder. A source between
/// two profiles also gets the larger one, clipped to its own size.
fn select_profiles(
    profiles: &[TranscodingProfile],
    source_size: u32,
    allow_upscale: bool,
) -> Vec<&TranscodingProfile> {
    let mut ordered: Vec<_> = profiles.iter().collect();
    ordered.sort_by_key(|profile| profile.maximum_height);
    if allow_upscale {
        return ordered;
    }
    let fitting = ordered
        .iter()
        .filter(|profile| profile.maximum_height <= source_size)
        .count();
    let reaches_source = fitting > 0 && ordered[fitting - 1].maximum_height == source_size;
    let count = if reaches_source { fitting } else { fitting + 1 };
    ordered.truncate(count);
    ordered
}

/// Scales so that the shorter side matches the profile. Codecs with chroma
/// subsampling require even dimensions.
fn scaled_dimensions(
    source_width: u32,
    source_height: u32,
    maximum_size: u32,
    allow_upscale: bool,
) -> (u32, u32) {
    let (short, long) = if source_width < source_height {
        (source_width, source_height)
    } else {
        (source_height, source_width)
    };
    let target = if allow_upscale {
        maximum_size
    } else {
        maximum_size.min(short)
    };
    let short_target = (target & !1).max(2);
    let scaled = (u64::from(long) * u64::from(short_target) + u64::from(short) / 2)
        / u64::from(short.max(1));
    let long_target = (u32::try_from(scaled).unwrap_or(u32::MAX) & !1).max(2);
    if source_width < source_height {
        (short_target, long_target)
    } else {
        (long_target, short_target)
    }
}

/// Extracts a still image. Returns `false` when the source has no frame at
/// the configured position.
pub async fn generate_poster(
    source: &Path,
    destination: &Path,
    probe: &MediaProbe,
    config: &TranscodingConfig,
) -> anyhow::Result<bool> {
    let (Some(video_index), Some(width), Some(height)) =
        (probe.video_index, probe.width, probe.height)
    else {
        return Ok(false);
    };
    let (width, height) = scaled_dimensions(width, height, config.poster_maximum_height, false);
    #[allow(clippy::cast_precision_loss)]
    let position = probe.duration_ms.unwrap_or(0) as f64 / 1000.0 * config.poster_position_fraction;
    let mut command = Command::new(&config.ffmpeg_path);
    command
        .args(["-hide_banner", "-nostdin", "-y", "-ss"])
        .arg(format!("{position:.3}"))
        .arg("-i")
        .arg(source)
        .arg("-map")
        .arg(format!("0:{video_index}"))
        .args(["-frames:v", "1", "-vf"])
        .arg(format!(
            "scale={width}:{height}:flags={},setsar=1",
            config.scaling_flags
        ))
        .args(["-q:v", "3", "-f", "image2", "-update", "1"])
        .arg(destination);
    run_command(&mut command, config.command_timeout_seconds)
        .await
        .context("generate poster")?;
    Ok(tokio::fs::metadata(destination)
        .await
        .is_ok_and(|metadata| metadata.len() > 0))
}

async fn transcode_profile(
    input: Input<'_>,
    directory: &Path,
    playlist_path: &Path,
    profile: &TranscodingProfile,
    (width, height): (u32, u32),
    config: &TranscodingConfig,
) -> anyhow::Result<()> {
    let gop =
        u64::from(profile.frame_rate).saturating_mul(u64::from(config.segment_duration_seconds));
    let mut command = Command::new(&config.ffmpeg_path);
    command.arg("-hide_banner").arg("-nostdin").arg("-y");
    command.args(&config.extra_input_arguments);
    command.arg("-i").arg(input.source);
    command
        .arg("-map")
        .arg(format!("0:{}", input.video_index))
        .arg("-map")
        .arg("0:a:0?")
        .arg("-vf")
        .arg(format!(
            "scale={width}:{height}:flags={},setsar=1",
            config.scaling_flags
        ))
        .arg("-c:v")
        .arg(&profile.video_codec)
        .arg("-preset")
        .arg(&profile.preset)
        .arg("-profile:v")
        .arg(&profile.profile)
        .arg("-pix_fmt")
        .arg(&profile.pixel_format)
        .arg("-r")
        .arg(profile.frame_rate.to_string())
        .arg("-b:v")
        .arg(format!("{}k", profile.video_bitrate_kbps))
        .arg("-maxrate")
        .arg(format!("{}k", profile.maximum_video_bitrate_kbps))
        .arg("-bufsize")
        .arg(format!("{}k", profile.video_buffer_kbps))
        .arg("-g")
        .arg(gop.to_string())
        .arg("-keyint_min")
        .arg(gop.to_string())
        .arg("-sc_threshold")
        .arg("0")
        .arg("-force_key_frames")
        .arg(format!(
            "expr:gte(t,n_forced*{})",
            config.segment_duration_seconds
        ))
        .arg("-c:a")
        .arg(&profile.audio_codec)
        .arg("-b:a")
        .arg(format!("{}k", profile.audio_bitrate_kbps))
        .arg("-ar")
        .arg(config.audio_sample_rate_hz.to_string())
        .arg("-ac")
        .arg(config.audio_channels.to_string())
        .arg("-threads")
        .arg(config.ffmpeg_threads.to_string())
        .arg("-f")
        .arg("hls")
        .arg("-hls_time")
        .arg(config.segment_duration_seconds.to_string())
        .arg("-hls_playlist_type")
        .arg(&config.hls_playlist_type);
    if !config.hls_flags.is_empty() {
        command.arg("-hls_flags").arg(config.hls_flags.join("+"));
    }
    match config.segment_format {
        SegmentFormat::Fmp4 => {
            command
                .arg("-hls_segment_type")
                .arg("fmp4")
                .arg("-hls_fmp4_init_filename")
                .arg(&config.fmp4_init_filename)
                .arg("-hls_segment_filename")
                .arg(directory.join(&config.fmp4_segment_filename_pattern));
        }
        SegmentFormat::MpegTs => {
            command
                .arg("-hls_segment_filename")
                .arg(directory.join(&config.mpegts_segment_filename_pattern));
        }
    }
    command
        .args(&config.extra_output_arguments)
        .arg(playlist_path);
    run_command(&mut command, config.command_timeout_seconds)
        .await
        .with_context(|| format!("transcode profile {}", profile.name))?;
    Ok(())
}

async fn write_master_playlist(
    root: &Path,
    variants: &[GeneratedVariant],
    config: &TranscodingConfig,
) -> anyhow::Result<()> {
    let mut master = format!("#EXTM3U\n#EXT-X-VERSION:{}\n", config.hls_version);
    for variant in variants {
        master.push_str(&format!(
            "#EXT-X-STREAM-INF:BANDWIDTH={},RESOLUTION={}x{},CODECS=\"{}\"\n{}/{}\n",
            variant.bandwidth_bps,
            variant.width,
            variant.height,
            variant.codecs,
            variant.name,
            config.variant_playlist_filename,
        ));
    }
    tokio::fs::write(root.join(&config.master_playlist_filename), master).await?;
    Ok(())
}

async fn run_command(command: &mut Command, timeout_seconds: u64) -> anyhow::Result<()> {
    ensure_success(&execute(command, timeout_seconds).await?)
}

async fn execute(
    command: &mut Command,
    timeout_seconds: u64,
) -> anyhow::Result<std::process::Output> {
    command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let output = tokio::time::timeout(Duration::from_secs(timeout_seconds), command.output())
        .await
        .context("media command timed out")??;
    Ok(output)
}

fn ensure_success(output: &std::process::Output) -> anyhow::Result<()> {
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        bail!(
            "media command failed with {}: {}",
            output.status,
            stderr.trim()
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profiles() -> Vec<TranscodingProfile> {
        [360, 720, 1080]
            .into_iter()
            .map(|maximum_height| TranscodingProfile {
                name: format!("{maximum_height}p"),
                maximum_height,
                video_codec: "libx264".to_owned(),
                video_bitrate_kbps: 1,
                maximum_video_bitrate_kbps: 1,
                video_buffer_kbps: 1,
                audio_codec: "aac".to_owned(),
                audio_bitrate_kbps: 1,
                preset: String::new(),
                profile: String::new(),
                pixel_format: String::new(),
                frame_rate: 30,
                hls_video_codec: String::new(),
                hls_audio_codec: String::new(),
            })
            .collect()
    }

    fn selected(source_size: u32) -> Vec<u32> {
        select_profiles(&profiles(), source_size, false)
            .into_iter()
            .map(|profile| profile.maximum_height)
            .collect()
    }

    #[test]
    fn renditions_cover_the_source_resolution() {
        assert_eq!(selected(240), [360]);
        assert_eq!(selected(360), [360]);
        assert_eq!(selected(480), [360, 720], "480p is not reduced to 360p");
        assert_eq!(selected(720), [360, 720]);
        assert_eq!(selected(2160), [360, 720, 1080]);
    }

    #[test]
    fn scaling_preserves_aspect_ratio_and_even_dimensions() {
        assert_eq!(scaled_dimensions(1920, 1080, 720, false), (1280, 720));
        assert_eq!(scaled_dimensions(1280, 720, 1080, false), (1280, 720));
        assert_eq!(scaled_dimensions(853, 480, 360, false), (640, 360));
        assert_eq!(scaled_dimensions(1080, 1920, 720, false), (720, 1280));
    }

    #[test]
    fn rotated_and_anamorphic_streams_use_their_displayed_size() {
        let stream = |json: &str| serde_json::from_str::<ProbeStream>(json).expect("stream");
        assert_eq!(
            stream(
                r#"{"width":1920,"height":1080,"side_data_list":[{"side_data_type":"Display Matrix","rotation":-90}]}"#
            )
            .display_size(),
            Some((1080, 1920))
        );
        assert_eq!(
            stream(r#"{"width":720,"height":576,"sample_aspect_ratio":"64:45"}"#).display_size(),
            Some((1024, 576))
        );
        assert_eq!(
            stream(r#"{"width":640,"height":360,"sample_aspect_ratio":"0:1"}"#).display_size(),
            Some((640, 360))
        );
    }
}
