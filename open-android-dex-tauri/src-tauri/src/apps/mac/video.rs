//! A Mac window's picture: the phone's H.264, handed to an
//! AVSampleBufferDisplayLayer as each frame arrives.
//!
//! The layer is macOS's own way to show a stream: it decodes on the media
//! engine (VideoToolbox) and the window server composites its decoded
//! surfaces as they are, so nothing here decodes, copies or draws. Each frame
//! is marked to be shown at once, the moment it is decoded, rather than at
//! its timestamp: the phone already sent it when it was composed.
//!
//! What the layer wants is not quite what the phone sends (h264.rs): the
//! parameter sets become a format description, and every frame's NAL units
//! go after their lengths instead of start codes.

use std::ffi::c_void;
use std::ptr::{self, NonNull};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Once};
use std::time::{Duration, Instant};

use objc2::rc::Retained;
use objc2_av_foundation::{AVLayerVideoGravityResize, AVQueuedSampleBufferRenderingStatus, AVSampleBufferDisplayLayer};
use objc2_core_foundation::{kCFBooleanTrue, CFMutableDictionary, CFRetained, CFString, CFType};
use objc2_core_media::{
    kCMBlockBufferCustomBlockSourceVersion, kCMFormatDescriptionColorPrimaries_ITU_R_709_2,
    kCMFormatDescriptionExtension_ColorPrimaries, kCMFormatDescriptionExtension_TransferFunction,
    kCMFormatDescriptionTransferFunction_sRGB, kCMSampleAttachmentKey_DisplayImmediately, kCMVideoCodecType_H264,
    CMBlockBuffer, CMBlockBufferCustomBlockSource, CMFormatDescription, CMSampleBuffer, CMVideoFormatDescriptionCreate,
    CMVideoFormatDescriptionCreateFromH264ParameterSets, CMVideoFormatDescriptionGetDimensions,
};

use super::super::{h264, wire};

/// The layer, which the link's reader feeds from its own thread: enqueuing,
/// flushing and reading its status are what AVFoundation means to be done
/// from a media queue, never only the main one. Made, placed and released on
/// the main thread.
pub struct Layer(pub Retained<AVSampleBufferDisplayLayer>);
// SAFETY: see above — only the queue-side methods are used off the main thread.
unsafe impl Send for Layer {}

/// A format description is immutable once made.
struct Format(CFRetained<CMFormatDescription>);
// SAFETY: CoreMedia's format descriptions are immutable CF objects.
unsafe impl Send for Format {}

/// A new display layer for a window's picture, stretched to the frame it is
/// given (the window lays it out so the phone's padding falls outside).
pub fn new_layer() -> Retained<AVSampleBufferDisplayLayer> {
    unsafe {
        let layer = AVSampleBufferDisplayLayer::new();
        if let Some(gravity) = AVLayerVideoGravityResize {
            layer.setVideoGravity(gravity);
        }
        layer
    }
}

/// The parameter sets of an H.264 stream, 320 pixels by 240: any will do for [`warm_up`].
const ANY_SPS: [u8; 24] = [
    0x67, 0x4d, 0x40, 0x0d, 0xec, 0xa0, 0xa0, 0xfd, 0x80, 0x88, 0x00, 0x00, 0x03, 0x00, 0x08, 0x00, 0x00, 0x03, 0x01, 0xe0,
    0x78, 0xa1, 0x4c, 0xb0,
];
const ANY_PPS: [u8; 5] = [0x68, 0xeb, 0xe3, 0xcb, 0x20];

/// The first picture a program hands to macOS takes a tenth of a second longer
/// than every other: only then does macOS load its decoder and start what is
/// behind it. This has it do so on a thread of its own, while the phone is
/// still being asked for that picture. Making a decoder is all it takes; it is
/// let go of again at once. Once in the program's life.
pub fn warm_up() {
    #[link(name = "VideoToolbox", kind = "framework")]
    unsafe extern "C" {
        fn VTDecompressionSessionCreate(
            allocator: *const c_void,
            format: &CMFormatDescription,
            decoder: *const c_void,
            buffers: *const c_void,
            callback: *const c_void,
            session: &mut *mut CFType,
        ) -> i32;
        fn VTDecompressionSessionInvalidate(session: &CFType);
    }
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let _ = std::thread::Builder::new().name("apps-decoder".into()).spawn(|| {
            let Ok(format) = format_for(&ANY_SPS, &ANY_PPS) else { return };
            let mut made = ptr::null_mut();
            // SAFETY: nothing but the stream's description is asked for, and what comes back is ours to let go of.
            unsafe {
                VTDecompressionSessionCreate(ptr::null(), &format, ptr::null(), ptr::null(), ptr::null(), &mut made);
                if let Some(session) = NonNull::new(made).map(|m| CFRetained::from_raw(m)) {
                    VTDecompressionSessionInvalidate(&session);
                }
            }
        });
    });
}

/// How many pictures may wait for macOS's decoder, and for how long that many.
/// It has each done within a few milliseconds. One slower than they come, as in
/// a Mac that is a virtual machine, would fall behind further with every one for
/// as long as the window is open.
const MOST_WAITING: usize = 45;
const LONGEST_SO: Duration = Duration::from_secs(1);

/// What came of one piece of the stream.
#[derive(Debug, PartialEq, Eq)]
pub enum Fed {
    /// A frame went to the layer to be shown.
    Shown,
    /// Nothing to show: parameter sets, or a frame before the key frame it needs.
    Nothing,
    /// The layer's decoder gave up; it has been reset, and the phone should send a key frame.
    WantsKeyFrame,
}

/// The stream as the layer has it.
pub struct Feed {
    layer: Option<Layer>,
    format: Option<Format>,
    /// The parameter sets the format was made from, to tell a new stream from the same.
    sets: Option<(Vec<u8>, Vec<u8>)>,
    /// Frames wait for a key frame: at the start, after a new format, after a failure.
    want_key: bool,
    queue: Queue,
    /// The layer had too many to decode once, which the log hears once.
    slow: bool,
}

/// How many frames the layer has still to decode ([`Held`]), and since when too many.
#[derive(Default)]
struct Queue {
    waiting: Arc<AtomicUsize>,
    many_since: Option<Instant>,
}

impl Queue {
    /// macOS does not catch up with them. Many that came at once, after a gap in
    /// the Wi‑Fi, are no such thing: it is done with them in a moment. And the
    /// last of them may be the last there is for now: thrown away, it is not
    /// made good before something changes on the phone.
    fn falls_behind(&mut self, now: Instant) -> bool {
        if self.waiting.load(Ordering::SeqCst) <= MOST_WAITING {
            self.many_since = None;
            return false;
        }
        now.duration_since(*self.many_since.get_or_insert(now)) > LONGEST_SO
    }
}

impl Feed {
    pub fn new() -> Self {
        Feed { layer: None, format: None, sets: None, want_key: true, queue: Queue::default(), slow: false }
    }

    /// The window's layer arrives, another takes its place, or it goes (the
    /// window closing): main thread. A new one knows nothing of the stream yet.
    pub fn set_layer(&mut self, layer: Option<Layer>) -> Option<Layer> {
        self.want_key = true;
        self.queue = Queue::default();
        std::mem::replace(&mut self.layer, layer)
    }

    /// One piece of the stream, as the wire brings it.
    pub fn push(&mut self, flags: u8, data: &[u8]) -> Result<Fed, String> {
        let units = h264::nal_units(data);
        // A new stream's parameter sets: in their own buffer, or ahead of a key frame.
        if let Some(sets) = h264::parameter_sets(&units) {
            if self.sets.as_ref() != Some(&sets) {
                self.format = Some(Format(format_for(&sets.0, &sets.1)?));
                self.sets = Some(sets);
                self.want_key = true;
            }
        }
        if flags & wire::VIDEO_CONFIG != 0 {
            return Ok(Fed::Nothing);
        }
        let (Some(layer), Some(format)) = (&self.layer, &self.format) else { return Ok(Fed::Nothing) };
        #[allow(deprecated)] // the layer's own queue, for macOS 11 to 13 as well as 14 on
        unsafe {
            if layer.0.status() == AVQueuedSampleBufferRenderingStatus::Failed {
                let why = layer.0.error().map(|e| e.localizedDescription().to_string()).unwrap_or_default();
                log::warn!("apps: macOS could not decode the phone's picture ({why}); starting again from a key frame");
                layer.0.flush();
                self.want_key = true;
                return Ok(Fed::WantsKeyFrame);
            }
        }
        if self.want_key {
            if !h264::has_idr(&units) {
                return Ok(Fed::Nothing);
            }
            self.want_key = false;
        } else if self.queue.falls_behind(Instant::now()) {
            if !std::mem::replace(&mut self.slow, true) {
                log::warn!("apps: this Mac decodes slower than the phone's pictures come: some are left out");
            }
            #[allow(deprecated)]
            unsafe {
                layer.0.flush();
            }
            // Those are let go of by and by, and count no more.
            self.queue = Queue::default();
            self.want_key = true;
            return Ok(Fed::WantsKeyFrame);
        }
        let frame = h264::length_prefixed(&units);
        if frame.is_empty() {
            return Ok(Fed::Nothing);
        }
        let sample = sample_for(frame, &format.0, &self.queue.waiting)?;
        #[allow(deprecated)]
        unsafe {
            layer.0.enqueueSampleBuffer(&sample);
        }
        Ok(Fed::Shown)
    }
}

/// The format description of a stream with these parameter sets: what tells
/// the decoder the profile, the size and the crop.
fn format_for(sps: &[u8], pps: &[u8]) -> Result<CFRetained<CMFormatDescription>, String> {
    if sps.is_empty() || pps.is_empty() {
        return Err("empty parameter sets".into());
    }
    let pointers = [NonNull::from(&sps[0]), NonNull::from(&pps[0])];
    let sizes = [sps.len(), pps.len()];
    let mut out: *const CMFormatDescription = ptr::null();
    let status = unsafe {
        CMVideoFormatDescriptionCreateFromH264ParameterSets(
            None,
            2,
            NonNull::from(&pointers[0]),
            NonNull::from(&sizes[0]),
            4,
            NonNull::from(&mut out),
        )
    };
    match NonNull::new(out as *mut CMFormatDescription) {
        Some(p) if status == 0 => Ok(as_a_screen(unsafe { CFRetained::from_raw(p) })),
        _ => Err(format!("macOS refused the phone's parameter sets (OSStatus {status})")),
    }
}

/// The same stream, its colours said to be a screen's. What a phone draws is
/// sRGB, and its encoder leaves that as it is; but it marks the stream as a
/// camera's (BT.709's curve, sometimes an old television's primaries) or not at
/// all, and macOS, which goes by the marks, showed every dark tone too light.
/// How brightness and colour are told apart (the matrix) stays what the stream says.
fn as_a_screen(format: CFRetained<CMFormatDescription>) -> CFRetained<CMFormatDescription> {
    let mut out: *const CMFormatDescription = ptr::null();
    unsafe {
        let Some(marks) = CFMutableDictionary::new_copy(None, 0, format.extensions().as_deref()) else { return format };
        let mark = |key: &CFString, value: &CFString| {
            let (key, value) = (key as *const CFString, value as *const CFString);
            CFMutableDictionary::set_value(Some(&marks), key as *const c_void, value as *const c_void);
        };
        mark(kCMFormatDescriptionExtension_ColorPrimaries, kCMFormatDescriptionColorPrimaries_ITU_R_709_2);
        mark(kCMFormatDescriptionExtension_TransferFunction, kCMFormatDescriptionTransferFunction_sRGB);
        let size = CMVideoFormatDescriptionGetDimensions(&format);
        let status = CMVideoFormatDescriptionCreate(
            None,
            kCMVideoCodecType_H264,
            size.width,
            size.height,
            Some(&marks),
            NonNull::from(&mut out),
        );
        match NonNull::new(out as *mut CMFormatDescription) {
            Some(p) if status == 0 => CFRetained::from_raw(p),
            _ => format,
        }
    }
}

/// One frame's data while macOS has it, which is until it is decoded. It counts
/// among those waiting for that long.
struct Held {
    data: Vec<u8>,
    waiting: Arc<AtomicUsize>,
}

impl Held {
    fn new(data: Vec<u8>, waiting: &Arc<AtomicUsize>) -> Box<Held> {
        waiting.fetch_add(1, Ordering::SeqCst);
        Box::new(Held { data, waiting: waiting.clone() })
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        self.waiting.fetch_sub(1, Ordering::SeqCst);
    }
}

/// CoreMedia is done with a frame's data.
unsafe extern "C-unwind" fn let_go(held: *mut c_void, _data: NonNull<c_void>, _size: usize) {
    // SAFETY: the one given away with the block, and a block is let go of once.
    drop(unsafe { Box::from_raw(held as *mut Held) });
}

/// One frame as a sample buffer the layer shows the moment it is decoded.
fn sample_for(
    units: Vec<u8>,
    format: &CMFormatDescription,
    waiting: &Arc<AtomicUsize>,
) -> Result<CFRetained<CMSampleBuffer>, String> {
    let size = units.len();
    let held = Box::into_raw(Held::new(units, waiting));
    unsafe {
        // A block of the frame's own memory: nothing is copied, and it is told when that is done with.
        let source = CMBlockBufferCustomBlockSource {
            version: kCMBlockBufferCustomBlockSourceVersion,
            AllocateBlock: None,
            FreeBlock: Some(let_go),
            refCon: held as *mut c_void,
        };
        let mut block: *mut CMBlockBuffer = ptr::null_mut();
        let status = CMBlockBuffer::create_with_memory_block(
            None,
            (*held).data.as_mut_ptr() as *mut c_void,
            size,
            None,
            &source,
            0,
            size,
            0,
            NonNull::from(&mut block),
        );
        let block = match NonNull::new(block) {
            Some(b) if status == 0 => CFRetained::from_raw(b),
            _ => {
                drop(Box::from_raw(held));
                return Err(format!("no block for a frame (OSStatus {status})"));
            }
        };
        let mut sample: *mut CMSampleBuffer = ptr::null_mut();
        let status = CMSampleBuffer::create_ready(
            None,
            Some(&block),
            Some(format),
            1,
            0,
            ptr::null(),
            1,
            &size,
            NonNull::from(&mut sample),
        );
        let sample = match NonNull::new(sample) {
            Some(s) if status == 0 => CFRetained::from_raw(s),
            _ => return Err(format!("no sample for a frame (OSStatus {status})")),
        };
        if let Some(attachments) = sample.sample_attachments_array(true) {
            let first = attachments.value_at_index(0) as *const CFMutableDictionary;
            if let (Some(dict), Some(yes)) = (first.as_ref(), kCFBooleanTrue) {
                CFMutableDictionary::set_value(
                    Some(dict),
                    kCMSampleAttachmentKey_DisplayImmediately as *const _ as *const c_void,
                    yes as *const _ as *const c_void,
                );
            }
        }
        Ok(sample)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_counts_until_macos_is_done_with_it() {
        let waiting = Arc::default();
        let format = format_for(&ANY_SPS, &ANY_PPS).unwrap();
        let first = sample_for(vec![0, 0, 0, 1, 0x09], &format, &waiting).unwrap();
        let second = sample_for(vec![0, 0, 0, 1, 0x09], &format, &waiting).unwrap();
        assert_eq!(waiting.load(Ordering::SeqCst), 2);
        assert_eq!(unsafe { first.total_sample_size() }, 5);
        drop(first);
        assert_eq!(waiting.load(Ordering::SeqCst), 1);
        drop(second);
        assert_eq!(waiting.load(Ordering::SeqCst), 0);
        // One without data is refused, and counts for nothing.
        assert!(sample_for(Vec::new(), &format, &waiting).is_err());
        assert_eq!(waiting.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn many_at_once_are_no_decoder_that_falls_behind() {
        let mut queue = Queue::default();
        let start = Instant::now();
        let mut behind = |waiting: usize, after_ms: u64| {
            queue.waiting.store(waiting, Ordering::SeqCst);
            queue.falls_behind(start + Duration::from_millis(after_ms))
        };
        // Three seconds of them at once, and half a second later they are done.
        assert!(!behind(180, 0) && !behind(60, 400) && !behind(3, 500));
        // More come than it gets done.
        assert!(!behind(46, 900) && !behind(60, 1800));
        assert!(behind(75, 2000));
    }
}
