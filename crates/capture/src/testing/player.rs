//! Reads a video the way the app plays it: with the source reader of Media Foundation.

use std::ffi::c_void;
use std::ptr::null_mut;

use windows::Win32::Media::MediaFoundation::{
    IMFAttributes, IMFByteStream, IMFMediaType, IMFSample, IMFSourceReader, MF_MT_FRAME_SIZE,
    MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE, MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING,
    MF_SOURCE_READER_FIRST_VIDEO_STREAM, MF_SOURCE_READERF_ENDOFSTREAM, MFMediaType_Video,
    MFSampleExtension_CleanPoint, MFVideoFormat_RGB32,
};
use windows::Win32::System::Com::StructuredStorage::CreateStreamOnHGlobal;
use windows::Win32::System::Com::{IStream, STREAM_SEEK_SET};
use windows::core::{HRESULT, Interface, s, w};

use crate::encoder::{Session, created, function};
use crate::frame::Frame;

const VIDEO: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;

type Create = unsafe extern "system" fn(*mut *mut c_void) -> HRESULT;
type CreateAttributes = unsafe extern "system" fn(*mut *mut c_void, u32) -> HRESULT;
type Wrap = unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT;
type OpenReader = unsafe extern "system" fn(*mut c_void, *mut c_void, *mut *mut c_void) -> HRESULT;

/// A picture as it is stored in the file. Times are steps of 100 nanoseconds.
#[derive(Debug, PartialEq, Eq)]
pub struct Stored {
    pub time: i64,
    pub duration: i64,
    pub is_key: bool,
}

pub fn stored(file: &[u8]) -> Vec<Stored> {
    read(file, false, |sample, _| unsafe {
        Stored {
            time: sample.GetSampleTime().unwrap(),
            duration: sample.GetSampleDuration().unwrap(),
            is_key: sample.GetUINT32(&MFSampleExtension_CleanPoint).unwrap_or(0) != 0,
        }
    })
}

/// The pictures as a user sees them. Windows converts the colors as the file tells.
pub fn shown(file: &[u8]) -> Vec<Frame> {
    read(file, true, |sample, media_type| unsafe {
        let size = media_type.GetUINT64(&MF_MT_FRAME_SIZE).unwrap();
        let (width, height) = ((size >> 32) as u32, size as u32);
        // H.264 stores blocks of 16 pixels, and the reader does not cut off the rest of them.
        let [stored_width, stored_height] = [width, height].map(|side| side.next_multiple_of(16));
        let buffer = sample.ConvertToContiguousBuffer().unwrap();
        let (mut data, mut length) = (null_mut(), 0);
        buffer.Lock(&mut data, None, Some(&mut length)).unwrap();
        assert_eq!(length, stored_width * stored_height * 4);
        let lines = std::slice::from_raw_parts(data, length as usize)
            .chunks_exact(stored_width as usize * 4)
            .take(height as usize)
            .flat_map(|line| &line[..width as usize * 4]);
        let mut pixels: Vec<u8> = lines.copied().collect();
        buffer.Unlock().unwrap();
        for [blue, _, red, alpha] in pixels.as_chunks_mut().0 {
            std::mem::swap(blue, red);
            *alpha = 255;
        }
        Frame {
            width,
            height,
            pixels,
        }
    })
}

fn read<T>(file: &[u8], decode: bool, take: impl Fn(&IMFSample, &IMFMediaType) -> T) -> Vec<T> {
    let _session = Session::start().unwrap();
    unsafe {
        let stream: IStream = CreateStreamOnHGlobal(Default::default(), true).unwrap();
        stream
            .Write(file.as_ptr().cast(), file.len() as u32, None)
            .ok()
            .unwrap();
        stream.Seek(0, STREAM_SEEK_SET, None).unwrap();

        let platform = w!("mfplat.dll");
        let wrap: Wrap = function(platform, s!("MFCreateMFByteStreamOnStream")).unwrap();
        let bytes: IMFByteStream = created(|object| wrap(stream.as_raw(), object)).unwrap();
        let create: CreateAttributes = function(platform, s!("MFCreateAttributes")).unwrap();
        let attributes: IMFAttributes = created(|object| create(object, 1)).unwrap();
        attributes
            .SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1)
            .unwrap();
        let open: OpenReader = function(
            w!("mfreadwrite.dll"),
            s!("MFCreateSourceReaderFromByteStream"),
        )
        .unwrap();
        let reader: IMFSourceReader =
            created(|object| open(bytes.as_raw(), attributes.as_raw(), object)).unwrap();

        if decode {
            let create: Create = function(platform, s!("MFCreateMediaType")).unwrap();
            let wanted: IMFMediaType = created(|object| create(object)).unwrap();
            wanted
                .SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
                .unwrap();
            wanted
                .SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)
                .unwrap();
            reader.SetCurrentMediaType(VIDEO, None, &wanted).unwrap();
        }
        let media_type = reader.GetCurrentMediaType(VIDEO).unwrap();
        let mut pictures = Vec::new();
        loop {
            let (mut flags, mut sample) = (0, None);
            reader
                .ReadSample(VIDEO, 0, None, Some(&mut flags), None, Some(&mut sample))
                .unwrap();
            pictures.extend(sample.map(|sample| take(&sample, &media_type)));
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                return pictures;
            }
        }
    }
}
