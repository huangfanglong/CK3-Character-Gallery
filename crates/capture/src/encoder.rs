//! Compresses pictures with the H.264 encoder that is part of Windows.

use std::ffi::c_void;
use std::marker::PhantomData;
use std::mem::{ManuallyDrop, transmute_copy};
use std::ptr::null_mut;
use std::sync::OnceLock;

use windows::Win32::Media::MediaFoundation::{
    CLSID_MSH264EncoderMFT, CODECAPI_AVEncCommonQuality, CODECAPI_AVEncCommonRateControlMode,
    CODECAPI_AVEncH264CABACEnable, CODECAPI_AVEncMPVDefaultBPictureCount, CODECAPI_AVEncMPVGOPSize,
    CODECAPI_AVEncNumWorkerThreads, ICodecAPI, IMFMediaBuffer, IMFMediaType, IMFSample,
    IMFTransform, MF_E_TRANSFORM_NEED_MORE_INPUT, MF_MT_AVG_BITRATE, MF_MT_FRAME_RATE,
    MF_MT_FRAME_SIZE, MF_MT_INTERLACE_MODE, MF_MT_MAJOR_TYPE, MF_MT_MPEG2_PROFILE, MF_MT_SUBTYPE,
    MF_VERSION, MFMediaType_Video, MFSTARTUP_LITE, MFT_MESSAGE_COMMAND_DRAIN,
    MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, MFT_MESSAGE_NOTIFY_END_OF_STREAM,
    MFT_MESSAGE_NOTIFY_START_OF_STREAM, MFT_OUTPUT_DATA_BUFFER, MFVideoFormat_H264,
    MFVideoFormat_NV12, MFVideoInterlace_Progressive, eAVEncCommonRateControlMode_Quality,
    eAVEncH264VProfile_High,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows::Win32::System::Variant::VARIANT;
use windows::core::{Error, HRESULT, Interface, PCSTR, PCWSTR, Result as WindowsResult, s, w};
use windows_sys::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};

use crate::frame::Frame;
use crate::h264;
use crate::mp4::{Sample, Video};
use crate::pace::FRAME_TIME;
use crate::settings::{FRAMES_PER_SECOND, MAX_VIDEO_BYTES};

pub(crate) const MISSING: &str =
    "Windows' video encoder is missing. Install the Media Feature Pack to record live portraits.";
const TOO_LARGE: &str = "Captured video exceeds the 75 MiB limit.";
const KEY_FRAME_INTERVAL: u32 = FRAMES_PER_SECOND * 2;
/// The encoder needs a target, but follows the quality.
const BITRATE: u32 = 6_000_000;

/// Windows counts time in steps of 100 nanoseconds.
const TICKS_PER_MICROSECOND: i64 = 10;

/// Compresses pictures and keeps them in memory. Every picture depends only on earlier ones, so
/// the video can be cut after any of them.
pub(crate) struct Encoder {
    transform: IMFTransform,
    /// Must outlive everything that belongs to Media Foundation.
    session: Session,
    output_bytes: u32,
    video: Video,
    bytes: usize,
}

impl Encoder {
    /// Starts the encoder on this thread. Width and height must be even.
    pub fn open(width: u16, height: u16) -> Result<Encoder, String> {
        let session = Session::start()?;
        // SAFETY: COM runs on this thread as long as `session` exists.
        let transform =
            unsafe { CoCreateInstance(&CLSID_MSH264EncoderMFT, None, CLSCTX_INPROC_SERVER) };
        let transform: IMFTransform = transform.map_err(|_| MISSING)?;
        let output_bytes = configure(&transform, session.library, width, height)
            .map_err(|error| describe("Video recording could not start", &error))?;
        let video = Video {
            width,
            height,
            sequence_parameters: Vec::new(),
            picture_parameters: Vec::new(),
            samples: Vec::new(),
        };
        Ok(Encoder {
            transform,
            session,
            output_bytes,
            video,
            bytes: 0,
        })
    }

    /// Adds a picture with its time in microseconds.
    pub fn encode(&mut self, frame: &Frame, time: u64) -> Result<(), String> {
        self.put(frame, time)
            .and_then(|()| self.collect())
            .map_err(failed)?;
        if self.bytes > MAX_VIDEO_BYTES {
            Err(TOO_LARGE.into())
        } else {
            Ok(())
        }
    }

    /// Waits for the last pictures.
    pub fn finish(mut self) -> Result<Video, String> {
        // SAFETY: the messages need no parameter.
        let drained = unsafe {
            self.transform
                .ProcessMessage(MFT_MESSAGE_NOTIFY_END_OF_STREAM, 0)
                .and_then(|()| self.transform.ProcessMessage(MFT_MESSAGE_COMMAND_DRAIN, 0))
        };
        drained.and_then(|()| self.collect()).map_err(failed)?;
        if let Some(named) = h264::with_bt709(&self.video.sequence_parameters) {
            self.video.sequence_parameters = named;
        }
        Ok(self.video)
    }

    fn put(&mut self, frame: &Frame, time: u64) -> WindowsResult<()> {
        let bytes = frame.width * frame.height * 3 / 2;
        let sample = self.session.library.sample(bytes)?;
        // SAFETY: the buffer has room for `bytes` and stays locked while it is filled.
        unsafe {
            let buffer = sample.GetBufferByIndex(0)?;
            let mut data = null_mut();
            buffer.Lock(&mut data, None, None)?;
            write_nv12(frame, std::slice::from_raw_parts_mut(data, bytes as usize));
            buffer.Unlock()?;
            buffer.SetCurrentLength(bytes)?;
            sample.SetSampleTime(time as i64 * TICKS_PER_MICROSECOND)?;
            sample.SetSampleDuration(FRAME_TIME as i64 * TICKS_PER_MICROSECOND)?;
            self.transform.ProcessInput(0, &sample, 0)
        }
    }

    /// Takes all pictures that are ready. The encoder works on several at once.
    fn collect(&mut self) -> WindowsResult<()> {
        loop {
            let sample = self.session.library.sample(self.output_bytes)?;
            let mut output = [MFT_OUTPUT_DATA_BUFFER {
                pSample: ManuallyDrop::new(Some(sample.clone())),
                ..Default::default()
            }];
            // SAFETY: the encoder writes into `sample` and may attach events, both are released.
            let result = unsafe {
                let result = self.transform.ProcessOutput(0, &mut output, &mut 0);
                ManuallyDrop::drop(&mut output[0].pSample);
                ManuallyDrop::drop(&mut output[0].pEvents);
                result
            };
            match result {
                Err(error) if error.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => return Ok(()),
                result => result?,
            }
            // SAFETY: the bytes are copied while the buffer is locked.
            let (time, stream) = unsafe {
                let buffer = sample.GetBufferByIndex(0)?;
                let (mut data, mut length) = (null_mut(), 0);
                buffer.Lock(&mut data, None, Some(&mut length))?;
                let stream = std::slice::from_raw_parts(data, length as usize).to_vec();
                buffer.Unlock()?;
                (sample.GetSampleTime()?, stream)
            };
            self.add((time / TICKS_PER_MICROSECOND) as u64, &stream);
        }
    }

    /// Keeps the picture itself and, once, the parameters that all pictures share. An MP4 file
    /// stores them apart from the pictures.
    fn add(&mut self, time: u64, stream: &[u8]) {
        let mut sample = Sample {
            time,
            is_key: false,
            data: Vec::with_capacity(stream.len()),
        };
        for unit in h264::units(stream) {
            match h264::kind(unit) {
                h264::SEQUENCE_PARAMETERS => self.video.sequence_parameters = unit.to_vec(),
                h264::PICTURE_PARAMETERS => self.video.picture_parameters = unit.to_vec(),
                kind @ (h264::SLICE | h264::KEY_SLICE) => {
                    sample.is_key |= kind == h264::KEY_SLICE;
                    sample.data.extend((unit.len() as u32).to_be_bytes());
                    sample.data.extend(unit);
                }
                _ => {}
            }
        }
        self.bytes += sample.data.len();
        self.video.samples.push(sample);
    }
}

/// Returns the bytes that a compressed picture can need.
fn configure(
    transform: &IMFTransform,
    library: &Library,
    width: u16,
    height: u16,
) -> WindowsResult<u32> {
    let constant_quality = eAVEncCommonRateControlMode_Quality.0 as u32;
    let settings = [
        // With a target for the size, the quality would change while the loop goes on, and jump
        // where it starts over.
        (CODECAPI_AVEncCommonRateControlMode, constant_quality),
        (CODECAPI_AVEncCommonQuality, 100),
        (CODECAPI_AVEncMPVGOPSize, KEY_FRAME_INTERVAL),
        (CODECAPI_AVEncMPVDefaultBPictureCount, 0),
    ];
    let pair = |high: u32, low: u32| (u64::from(high) << 32) | u64::from(low);
    // SAFETY: all calls get valid interfaces and values of the documented types.
    unsafe {
        let codec: ICodecAPI = transform.cast()?;
        for (setting, value) in settings {
            codec.SetValue(&setting, &VARIANT::from(value))?;
        }
        // It also works without these two. By default, there is a thread for every processor.
        // Starting them holds up the first pictures, and the game needs the processors as well.
        let _ = codec.SetValue(&CODECAPI_AVEncNumWorkerThreads, &VARIANT::from(4u32));
        let _ = codec.SetValue(&CODECAPI_AVEncH264CABACEnable, &VARIANT::from(true));

        let output = library.media_type()?;
        output.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        output.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264)?;
        output.SetUINT64(&MF_MT_FRAME_SIZE, pair(width.into(), height.into()))?;
        output.SetUINT64(&MF_MT_FRAME_RATE, pair(FRAMES_PER_SECOND, 1))?;
        output.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
        output.SetUINT32(&MF_MT_AVG_BITRATE, BITRATE)?;
        output.SetUINT32(&MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_High.0 as u32)?;
        transform.SetOutputType(0, &output, 0)?;

        let input = library.media_type()?;
        output.CopyAllItems(&input)?;
        input.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)?;
        transform.SetInputType(0, &input, 0)?;

        transform.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
        transform.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;
        Ok(transform.GetOutputStreamInfo(0)?.cbSize)
    }
}

fn failed(error: Error) -> String {
    describe("Video recording failed", &error)
}

fn describe(what: &str, error: &Error) -> String {
    format!("{what} ({:#010x}).", error.code().0)
}

/// Converts a picture to the colors of BT.709 with limited range: first the brightness of every
/// pixel, then the two color values of every square of four pixels.
fn write_nv12(frame: &Frame, target: &mut [u8]) {
    let width = frame.width as usize;
    let (pixels, _) = frame.pixels.as_chunks::<4>();
    let (luma, colors) = target.split_at_mut(pixels.len());
    // The factors are shares of 65536. Half of that is added for rounding.
    for (luma, &[red, green, blue, _]) in luma.iter_mut().zip(pixels) {
        let [red, green, blue] = [red, green, blue].map(u32::from);
        let black = (16 << 16) + (1 << 15);
        *luma = ((black + 11966 * red + 40254 * green + 4064 * blue) >> 16) as u8;
    }
    for (lines, colors) in pixels
        .chunks_exact(width * 2)
        .zip(colors.chunks_exact_mut(width))
    {
        let (upper, lower) = lines.split_at(width);
        let squares = upper.as_chunks().0.iter().zip(lower.as_chunks().0);
        for (([a, b], [c, d]), color) in squares.zip(colors.as_chunks_mut().0) {
            // Sums of four pixels, so that everything is four times as large.
            let sum = |at: usize| {
                [a[at], b[at], c[at], d[at]]
                    .map(i32::from)
                    .iter()
                    .sum::<i32>()
            };
            let [red, green, blue] = [sum(0), sum(1), sum(2)];
            let gray = (128 << 18) + (1 << 17);
            *color = [
                ((gray - 6596 * red - 22188 * green + 28784 * blue) >> 18) as u8,
                ((gray + 28784 * red - 26145 * green - 2639 * blue) >> 18) as u8,
            ];
        }
    }
}

/// COM and Media Foundation on the current thread, which the session cannot leave.
pub(crate) struct Session {
    library: &'static Library,
    _stays_on_thread: PhantomData<*const ()>,
}

impl Session {
    pub fn start() -> Result<Session, String> {
        let library = Library::get().ok_or(MISSING)?;
        // SAFETY: both calls are undone when the session ends.
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED)
                .ok()
                .and_then(|()| {
                    (library.start)(MF_VERSION, MFSTARTUP_LITE)
                        .ok()
                        .inspect_err(|_| CoUninitialize())
                })
                .map_err(|error| describe("Video recording could not start", &error))?;
        }
        Ok(Session {
            library,
            _stays_on_thread: PhantomData,
        })
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // SAFETY: undoes what `start` did on the same thread.
        unsafe {
            let _ = (self.library.stop)();
            CoUninitialize();
        }
    }
}

/// The functions of Media Foundation that are needed. Some editions of Windows come without it,
/// and the app would not even start there if it were linked to it.
struct Library {
    start: unsafe extern "system" fn(u32, u32) -> HRESULT,
    stop: unsafe extern "system" fn() -> HRESULT,
    create_media_type: unsafe extern "system" fn(*mut *mut c_void) -> HRESULT,
    create_sample: unsafe extern "system" fn(*mut *mut c_void) -> HRESULT,
    create_buffer: unsafe extern "system" fn(u32, *mut *mut c_void) -> HRESULT,
}

impl Library {
    fn get() -> Option<&'static Library> {
        static LIBRARY: OnceLock<Option<Library>> = OnceLock::new();
        let name = w!("mfplat.dll");
        // SAFETY: the types in `Library` are those of the documentation.
        let load = || unsafe {
            Some(Library {
                start: function(name, s!("MFStartup"))?,
                stop: function(name, s!("MFShutdown"))?,
                create_media_type: function(name, s!("MFCreateMediaType"))?,
                create_sample: function(name, s!("MFCreateSample"))?,
                create_buffer: function(name, s!("MFCreateMemoryBuffer"))?,
            })
        };
        LIBRARY.get_or_init(load).as_ref()
    }

    fn media_type(&self) -> WindowsResult<IMFMediaType> {
        // SAFETY: the function returns an object of this kind.
        unsafe { created(|object| (self.create_media_type)(object)) }
    }

    /// A sample with one empty buffer that has room for `bytes`.
    fn sample(&self, bytes: u32) -> WindowsResult<IMFSample> {
        // SAFETY: the functions return objects of these kinds.
        unsafe {
            let sample: IMFSample = created(|object| (self.create_sample)(object))?;
            let buffer: IMFMediaBuffer = created(|object| (self.create_buffer)(bytes, object))?;
            sample.AddBuffer(&buffer)?;
            Ok(sample)
        }
    }
}

/// Finds a function in a library that is not on every computer. The library stays loaded.
///
/// # Safety
///
/// `F` must be the type of a pointer to this function.
pub(crate) unsafe fn function<F: Copy>(library: PCWSTR, name: PCSTR) -> Option<F> {
    const { assert!(size_of::<F>() == size_of::<usize>()) };
    // SAFETY: both names end with a zero, and the caller vouches for the type.
    unsafe {
        let module = LoadLibraryExW(library.0, null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
        if module.is_null() {
            return None;
        }
        GetProcAddress(module, name.0).map(|function| transmute_copy(&function))
    }
}

/// Takes over an object from a function that writes a pointer to it.
///
/// # Safety
///
/// If the function succeeds, the object must be of kind `T`.
pub(crate) unsafe fn created<T: Interface>(
    create: impl FnOnce(*mut *mut c_void) -> HRESULT,
) -> WindowsResult<T> {
    let mut object = null_mut();
    create(&mut object).ok()?;
    // SAFETY: the caller vouches for the kind, and the reference now belongs to the result.
    Ok(unsafe { T::from_raw(object) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::h264::tests::colors_of;
    use crate::mp4;
    use crate::testing::player::{self, Stored};
    use std::sync::LazyLock;

    const SIZE: usize = 450;

    /// A colorful picture with a square that moves.
    fn picture(index: usize) -> Frame {
        static BACKGROUND: LazyLock<Vec<u8>> = LazyLock::new(|| {
            let color = |at: usize| match (at % SIZE, at / SIZE) {
                (0..225, 0..225) => [200, 30, 40, 255],
                (_, 0..225) => [40, 160, 60, 255],
                (0..225, _) => [30, 60, 200, 255],
                (x, _) => [120, (x / 2) as u8, 90, 255],
            };
            (0..SIZE * SIZE).flat_map(color).collect()
        });
        let mut pixels = BACKGROUND.clone();
        let square = [235, 225, 205, 255].repeat(80);
        for y in 185..265 {
            let start = (y * SIZE + 20 + index * 5) * 4;
            pixels[start..start + square.len()].copy_from_slice(&square);
        }
        Frame {
            width: SIZE as u32,
            height: SIZE as u32,
            pixels,
        }
    }

    fn encode(times: &[u64]) -> Option<Video> {
        let mut encoder = match Encoder::open(SIZE as u16, SIZE as u16) {
            Err(message) if message == MISSING => {
                println!("skipped: this computer has no Media Foundation");
                return None;
            }
            encoder => encoder.unwrap(),
        };
        for (index, &time) in times.iter().enumerate() {
            encoder.encode(&picture(index), time).unwrap();
        }
        Some(encoder.finish().unwrap())
    }

    #[test]
    fn a_video_plays_as_it_was_recorded() {
        // One picture is missing and one is late.
        let mut times: Vec<u64> = (0..71).map(|index| 5_000 + index * FRAME_TIME).collect();
        times.remove(10);
        times[20] += 9_000;
        let Some(video) = encode(&times) else { return };
        let end = times[69] + 40_000;
        let file = mp4::write(&video, end).unwrap();

        let stored = player::stored(&file);
        let ends = times[1..].iter().chain([&end]);
        let expected: Vec<Stored> = times
            .iter()
            .zip(ends)
            .enumerate()
            .map(|(index, (time, end))| Stored {
                time: (time - times[0]) as i64 * TICKS_PER_MICROSECOND,
                duration: (end - time) as i64 * TICKS_PER_MICROSECOND,
                is_key: index % KEY_FRAME_INTERVAL as usize == 0,
            })
            .collect();
        assert_eq!(stored, expected);

        let shown = player::shown(&file);
        assert_eq!(shown.len(), times.len());
        for index in [0, 1, 30, 59, 60, 69] {
            let (shown, original) = (&shown[index], picture(index));
            assert_eq!((shown.width as usize, shown.height as usize), (SIZE, SIZE));
            let differences = shown
                .pixels
                .iter()
                .zip(&original.pixels)
                .map(|(a, b)| a.abs_diff(*b));
            let average = differences.map(f64::from).sum::<f64>() / original.pixels.len() as f64;
            assert!(average < 1.0, "picture {index} differs by {average}");
            // Four pixels share their color, so only edges may differ much.
            for (x, y) in [
                (10, 10),
                (440, 10),
                (10, 440),
                (440, 440),
                (60 + index * 5, 225),
            ] {
                let color = |frame: &Frame| {
                    let at = (y * SIZE + x) * 4;
                    [0, 1, 2].map(|channel| frame.pixels[at + channel])
                };
                let (shown, original) = (color(shown), color(&original));
                let is_close = shown.iter().zip(original).all(|(a, b)| a.abs_diff(b) <= 8);
                assert!(
                    is_close,
                    "picture {index} at {x}, {y}: {shown:?} for {original:?}"
                );
            }
        }
    }

    #[test]
    fn a_video_can_be_cut_after_any_picture() {
        let times: Vec<u64> = (0..64).map(|index| index * FRAME_TIME).collect();
        let Some(video) = encode(&times) else { return };
        let whole = player::shown(&mp4::write(&video, 64 * FRAME_TIME).unwrap());
        for count in [1, 2, 31, 60, 61] {
            let file = mp4::write(&video, count as u64 * FRAME_TIME).unwrap();
            assert!(
                player::shown(&file) == whole[..count],
                "the first {count} pictures"
            );
        }
    }

    #[test]
    fn the_stream_names_its_colors() {
        let Some(video) = encode(&[0]) else { return };
        assert_eq!(colors_of(&video.sequence_parameters), Some([1, 1, 1]));
    }

    #[test]
    fn a_video_cannot_grow_without_limit() {
        let Ok(mut encoder) = Encoder::open(SIZE as u16, SIZE as u16) else {
            return;
        };
        encoder.encode(&picture(0), 0).unwrap();
        encoder.bytes = MAX_VIDEO_BYTES + 1;
        let error = encoder.encode(&picture(1), FRAME_TIME).unwrap_err();
        assert_eq!(error, "Captured video exceeds the 75 MiB limit.");
    }

    /// The libraries without which Windows does not even start this program.
    fn needed_libraries() -> Vec<String> {
        let program = std::fs::read(std::env::current_exe().unwrap()).unwrap();
        let number = |at: usize, bytes: usize| {
            program[at..at + bytes]
                .iter()
                .rev()
                .fold(0, |sum, &byte| sum << 8 | usize::from(byte))
        };
        let header = number(0x3c, 4);
        let (section_count, optional_size) = (number(header + 6, 2), number(header + 20, 2));
        let optional = header + 24;
        assert_eq!(number(optional, 2), 0x20b, "a program for 64 bits");
        // Where something with this address in memory is in the file.
        let place = |address: usize| {
            let sections = (0..section_count).map(|index| optional + optional_size + index * 40);
            let [_, start, _, in_file] = sections
                .map(|section| [8, 12, 16, 20].map(|at| number(section + at, 4)))
                .find(|&[size, start, ..]| (start..start + size).contains(&address))
                .unwrap();
            address - start + in_file
        };
        let imports = place(number(optional + 120, 4));
        (0..)
            .map(|index| number(imports + index * 20 + 12, 4))
            .take_while(|&name| name != 0)
            .map(|name| {
                let name = program[place(name)..]
                    .split(|&byte| byte == 0)
                    .next()
                    .unwrap();
                String::from_utf8_lossy(name).to_lowercase()
            })
            .collect()
    }

    #[test]
    fn the_program_starts_without_media_foundation() {
        let libraries = needed_libraries();
        assert!(
            libraries.iter().any(|name| name == "user32.dll"),
            "{libraries:?}"
        );
        assert!(
            !libraries.iter().any(|name| name.starts_with("mf")),
            "{libraries:?}"
        );
    }

    #[test]
    fn colors_become_bt709_with_limited_range() {
        for (color, expected) in [
            ([0, 0, 0], [16, 128, 128]),
            ([255, 255, 255], [235, 128, 128]),
            ([128, 128, 128], [126, 128, 128]),
            ([255, 0, 0], [63, 102, 240]),
            ([0, 255, 0], [173, 42, 26]),
            ([0, 0, 255], [32, 240, 118]),
        ] {
            let [red, green, blue] = color;
            let frame = Frame {
                width: 4,
                height: 2,
                pixels: [red, green, blue, 255].repeat(8),
            };
            let mut nv12 = [0; 12];
            write_nv12(&frame, &mut nv12);
            assert_eq!(nv12[..8], [expected[0]; 8], "{color:?}");
            assert_eq!(nv12[8..], [expected[1], expected[2]].repeat(2), "{color:?}");
        }
    }

    #[test]
    fn four_pixels_share_their_color() {
        let (red, gray) = ([255, 0, 0, 255], [128, 128, 128, 255]);
        let frame = Frame {
            width: 4,
            height: 2,
            pixels: [red, gray, gray, gray, red, gray, gray, gray].concat(),
        };
        let mut nv12 = [0; 12];
        write_nv12(&frame, &mut nv12);
        assert_eq!(nv12[..8], [63, 126, 126, 126, 63, 126, 126, 126]);
        assert_eq!(nv12[8..], [115, 184, 128, 128]);
    }
}
