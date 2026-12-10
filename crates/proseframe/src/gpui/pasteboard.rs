#[cfg(target_os = "macos")]
use objc2::rc::Retained;
#[cfg(target_os = "macos")]
use objc2::runtime::{AnyClass, AnyObject};
#[cfg(target_os = "macos")]
use objc2::{class, msg_send, msg_send_id};
#[cfg(target_os = "macos")]
use objc2_foundation::{NSData, NSString};

#[cfg(target_os = "macos")]
const HTML_TYPE: &str = "public.html";

#[cfg(target_os = "macos")]
const TEXT_TYPE: &str = "public.utf8-plain-text";

#[cfg(target_os = "macos")]
fn general() -> Option<Retained<AnyObject>> {
    let class = AnyClass::get("NSPasteboard")?;
    // SAFETY: `+[NSPasteboard generalPasteboard]` takes no arguments and
    // returns an `NSPasteboard *` that may be nil, which is the
    // `Option<Retained<_>>` asked for; `msg_send_id!` retains it.
    // `NSPasteboard` is not main-thread-only (objc2-app-kit marks it
    // `InteriorMutable`), so any thread may ask.
    unsafe { msg_send_id![class, generalPasteboard] }
}

#[cfg(target_os = "macos")]
pub(crate) fn change_count() -> Option<isize> {
    let pasteboard = general()?;
    // SAFETY: `-[NSPasteboard changeCount]` takes no arguments and
    // returns an `NSInteger`, which is `isize`; objc2's debug
    // verification checks the encoding.
    Some(unsafe { msg_send![&*pasteboard, changeCount] })
}

#[cfg(target_os = "macos")]
pub(crate) fn write_html(html: &str, count: isize) -> bool {
    let Some(pasteboard) = general() else {
        return false;
    };
    if change_count() != Some(count) {
        return false;
    }
    let ty = NSString::from_str(HTML_TYPE);
    let data = NSData::with_bytes(html.as_bytes());
    // SAFETY: `+[NSArray arrayWithObject:]` takes one non-nil object
    // (`ty`, alive for the call) and returns a non-nil autoreleased array,
    // which `msg_send_id!` retains.
    let types: Retained<AnyObject> =
        unsafe { msg_send_id![class!(NSArray), arrayWithObject: &*ty] };
    let _: isize =
        unsafe { msg_send![&*pasteboard, addTypes: &*types, owner: std::ptr::null::<AnyObject>()] };
    // SAFETY: `-[NSPasteboard setData:forType:]` takes an `NSData *` and
    // an `NSString *`, both alive for the call, and returns a `BOOL`.
    unsafe { msg_send![&*pasteboard, setData: &*data, forType: &*ty] }
}

#[cfg(target_os = "macos")]
pub(crate) fn read_html(text: &str) -> Option<String> {
    let pasteboard = general()?;
    let text_type = NSString::from_str(TEXT_TYPE);
    // SAFETY: `-[NSPasteboard stringForType:]` takes an `NSString *`,
    // alive for the call, and returns an `NSString *` that may be nil,
    // which `msg_send_id!` retains.
    let on_board: Option<Retained<NSString>> =
        unsafe { msg_send_id![&*pasteboard, stringForType: &*text_type] };
    if on_board?.to_string() != text {
        return None;
    }
    let ty = NSString::from_str(HTML_TYPE);
    // SAFETY: `-[NSPasteboard dataForType:]` takes an `NSString *`, alive
    // for the call, and returns an `NSData *` that may be nil, which
    // `msg_send_id!` retains.
    let data: Option<Retained<NSData>> = unsafe { msg_send_id![&*pasteboard, dataForType: &*ty] };
    let data = data?;
    let bytes = data.bytes();
    if bytes.is_empty() {
        return None;
    }
    Some(decode(bytes))
}

#[cfg(target_os = "macos")]
fn decode(bytes: &[u8]) -> String {
    match bytes {
        [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        [0xFF, 0xFE, rest @ ..] => decode_utf16(rest, true),
        [0xFE, 0xFF, rest @ ..] => decode_utf16(rest, false),
        _ => String::from_utf8_lossy(bytes).into_owned(),
    }
}

#[cfg(target_os = "macos")]
fn decode_utf16(bytes: &[u8], little_endian: bool) -> String {
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|p| {
            if little_endian {
                u16::from_le_bytes(*p)
            } else {
                u16::from_be_bytes(*p)
            }
        })
        .collect();
    String::from_utf16_lossy(&units)
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn change_count() -> Option<isize> {
    None
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn write_html(_html: &str, _count: isize) -> bool {
    false
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn read_html(_text: &str) -> Option<String> {
    None
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    #[test]
    fn decodes_pasteboard_encodings() {
        assert_eq!(decode(b"<p>hi</p>"), "<p>hi</p>");
        assert_eq!(decode(b"\xEF\xBB\xBF<p>hi</p>"), "<p>hi</p>");
        let utf16: Vec<u8> = std::iter::once(0xFFu8)
            .chain(std::iter::once(0xFE))
            .chain("<p>".encode_utf16().flat_map(u16::to_le_bytes))
            .collect();
        assert_eq!(decode(&utf16), "<p>");
    }
}
