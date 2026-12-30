/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Data as OLE has it, for the clipboard and for drags.

use std::cell::RefCell;
use std::ffi::{OsString, c_void};
use std::mem::ManuallyDrop;
use std::ops::Deref;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::PathBuf;
use std::thread;
use std::time::Duration;

use windows::Win32::Foundation::{
    DATA_S_SAMEFORMATETC, DV_E_FORMATETC, E_NOTIMPL, E_OUTOFMEMORY, HGLOBAL,
    OLE_E_ADVISENOTSUPPORTED, S_OK,
};
use windows::Win32::System::Com::{
    DATADIR_GET, DVASPECT_CONTENT, FORMATETC, IAdviseSink, IDataObject, IDataObject_Impl,
    IEnumFORMATETC, IEnumSTATDATA, STGMEDIUM, STGMEDIUM_0, TYMED_HGLOBAL, TYMED_ISTREAM,
};
use windows::Win32::System::DataExchange::RegisterClipboardFormatW;
use windows::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use windows::Win32::System::Ole::{
    CF_DIB, CF_HDROP, CF_UNICODETEXT, OleFlushClipboard, OleGetClipboard, OleSetClipboard,
    ReleaseStgMedium,
};
use windows::Win32::UI::Shell::{DROPFILES, DragQueryFileW, HDROP, SHCreateStdEnumFmtEtc};
use windows::core::{BOOL, HRESULT, HSTRING, Interface, Ref, Result, implement};

use crate::core::transfer::{DataOffer, Format, Outgoing};
use crate::platform::Board;

const TRIES: u32 = 5;
const PRIVATE: &str = "org.lorius.private";

thread_local! {
    /// What this app put in the clipboard last. Not dropped as the process ends.
    static WRITTEN: RefCell<ManuallyDrop<Option<(IDataObject, DataOffer)>>> =
        const { RefCell::new(ManuallyDrop::new(None)) };
}

/// What an object made on the main thread holds, where the object is not agile.
pub(super) struct OnMain<T>(pub(super) T);

// SAFETY: the main thread is a single-threaded apartment. COM brings calls to an object of it that
// is not agile there, and the last release too.
unsafe impl<T> Send for OnMain<T> {}
unsafe impl<T> Sync for OnMain<T> {}

impl<T> Deref for OnMain<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.0
    }
}

fn registered(name: &str) -> u16 {
    unsafe { RegisterClipboardFormatW(&HSTRING::from(name)) as u16 }
}

/// Says in `data` that it is for no app but this one, which keeps what it is to itself.
pub(super) fn mark_private(data: &IDataObject) -> Result<()> {
    let mut mark = to_memory(&[0])?;
    let set = unsafe { data.SetData(&described(registered(PRIVATE)), &mark, true) };
    // It is the object's, unless that failed.
    set.inspect_err(|_| unsafe { ReleaseStgMedium(&mut mark) })
}

/// How `format` is called here. An image has another name besides.
fn name_of(format: Format) -> Option<u16> {
    Some(match format {
        Format::Text => CF_UNICODETEXT.0,
        Format::Url => registered("UniformResourceLocatorW"),
        Format::Files => CF_HDROP.0,
        Format::Image => registered("PNG"),
        Format::Html => registered("HTML Format"),
        Format::Custom(name) => registered(name),
        Format::Value(_) => return None,
    })
}

fn described(name: u16) -> FORMATETC {
    FORMATETC {
        cfFormat: name,
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
        ..FORMATETC::default()
    }
}

fn to_memory(bytes: &[u8]) -> Result<STGMEDIUM> {
    unsafe {
        let memory = GlobalAlloc(GMEM_MOVEABLE, bytes.len().max(1))?;
        let to = GlobalLock(memory).cast::<u8>();
        if to.is_null() {
            return Err(E_OUTOFMEMORY.into());
        }
        to.copy_from_nonoverlapping(bytes.as_ptr(), bytes.len());
        let _ = GlobalUnlock(memory);
        Ok(STGMEDIUM {
            tymed: TYMED_HGLOBAL.0 as u32,
            u: STGMEDIUM_0 { hGlobal: memory },
            pUnkForRelease: ManuallyDrop::new(None),
        })
    }
}

fn from_memory(memory: HGLOBAL) -> Option<Vec<u8>> {
    unsafe {
        let bytes = GlobalLock(memory).cast::<u8>();
        if bytes.is_null() {
            return None;
        }
        let bytes = std::slice::from_raw_parts(bytes, GlobalSize(memory)).to_vec();
        let _ = GlobalUnlock(memory);
        Some(bytes)
    }
}

fn wide(text: &str) -> Vec<u8> {
    let units = text.encode_utf16().chain([0]);
    units.flat_map(u16::to_le_bytes).collect()
}

fn narrow(bytes: &[u8]) -> String {
    let units = bytes.as_chunks::<2>().0.iter();
    let units = units.map(|&unit| u16::from_le_bytes(unit));
    let units: Vec<u16> = units.take_while(|&unit| unit != 0).collect();
    String::from_utf16_lossy(&units)
}

fn file_list(outgoing: &Outgoing) -> Vec<u8> {
    let start = size_of::<DROPFILES>() as u32;
    let mut bytes = Vec::from(start.to_le_bytes());
    // Where they were dropped, and whether that is outside of the content.
    bytes.extend([0; 12]);
    let is_wide = 1u32;
    bytes.extend(is_wide.to_le_bytes());
    for path in outgoing.files().iter().filter_map(|file| file.path()) {
        let units = path.as_os_str().encode_wide().chain([0]);
        bytes.extend(units.flat_map(u16::to_le_bytes));
    }
    bytes.extend([0; 2]);
    bytes
}

/// `html` with what says where it is, from the start of all of it.
fn placed_html(html: &str) -> Vec<u8> {
    const BEFORE: &str = "<html><body>\r\n<!--StartFragment-->";
    const AFTER: &str = "<!--EndFragment-->\r\n</body></html>";
    let head = |places: [usize; 4]| {
        let [start, end, from, to] = places;
        format!(
            "Version:0.9\r\nStartHTML:{start:010}\r\nEndHTML:{end:010}\r\n\
             StartFragment:{from:010}\r\nEndFragment:{to:010}\r\n"
        )
    };
    let start = head([0; 4]).len();
    let from = start + BEFORE.len();
    let to = from + html.len();
    let head = head([start, to + AFTER.len(), from, to]);
    format!("{head}{BEFORE}{html}{AFTER}\0").into_bytes()
}

fn html_in(bytes: &[u8]) -> Option<String> {
    let place = |name: &str| -> Option<usize> {
        let at = bytes
            .windows(name.len())
            .position(|w| w == name.as_bytes())?;
        let digits = bytes[at + name.len()..].iter();
        let digits: String = digits
            .take_while(|byte| byte.is_ascii_digit())
            .map(|&byte| char::from(byte))
            .collect();
        digits.parse().ok()
    };
    let html = bytes.get(place("StartFragment:")?..place("EndFragment:")?)?;
    Some(String::from_utf8_lossy(html).into_owned())
}

/// A picture for apps that do not know the better format, on white.
fn bitmap(outgoing: &Outgoing) -> Option<Vec<u8>> {
    let (width, height, pixels) = outgoing.pixels()?;
    let mut bytes = Vec::with_capacity(40 + pixels.len());
    bytes.extend(40u32.to_le_bytes());
    bytes.extend(width.to_le_bytes());
    bytes.extend(height.to_le_bytes());
    let (planes, bits) = (1u16, 32u16);
    bytes.extend(planes.to_le_bytes());
    bytes.extend(bits.to_le_bytes());
    bytes.extend([0; 24]);
    for row in pixels.chunks_exact(width as usize * 4).rev() {
        for &[b, g, r, a] in row.as_chunks::<4>().0 {
            let ground = 255 - a;
            bytes.extend([b, g, r].map(|c| c.saturating_add(ground)));
            bytes.push(255);
        }
    }
    Some(bytes)
}

/// The bitmap `bytes` as a file, which starts with where its pixels are.
fn bitmap_file(bytes: &[u8]) -> Option<Vec<u8>> {
    let long = |at: usize| -> Option<u32> {
        Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
    };
    const BITFIELDS: u32 = 3;
    let (header, compression, used) = (long(0)?, long(16)?, long(32)?);
    let bits = long(12)? >> 16;
    let masks = if header == 40 && compression == BITFIELDS {
        12
    } else {
        0
    };
    let colors = match used {
        0 if bits <= 8 => 1 << bits,
        used => used,
    };
    let pixels = 14 + header + masks + colors * 4;
    let mut file = b"BM".to_vec();
    file.extend((14 + bytes.len() as u32).to_le_bytes());
    file.extend([0; 4]);
    file.extend(pixels.to_le_bytes());
    file.extend(bytes);
    Some(file)
}

/// `outgoing` for others to ask for what is in it.
#[implement(IDataObject, Agile = false)]
pub(super) struct Offered {
    outgoing: OnMain<Outgoing>,
    /// What the system keeps with it, such as the picture of a drag.
    kept: OnMain<RefCell<Vec<(FORMATETC, Medium)>>>,
}

impl Offered {
    pub(super) fn object(outgoing: Outgoing) -> IDataObject {
        Self {
            outgoing: OnMain(outgoing),
            kept: OnMain(RefCell::default()),
        }
        .into()
    }

    fn names(&self) -> Vec<u16> {
        let formats = self.outgoing.formats();
        let mut names: Vec<u16> = formats.iter().filter_map(|&f| name_of(f)).collect();
        if formats.contains(&Format::Image) {
            names.push(CF_DIB.0);
        }
        names
    }

    fn bytes(&self, name: u16) -> Option<Vec<u8>> {
        let outgoing = &self.outgoing;
        let formats = outgoing.formats();
        if name == CF_DIB.0 && formats.contains(&Format::Image) {
            return bitmap(outgoing);
        }
        let mut formats = formats.into_iter();
        let format = formats.find(|&format| name_of(format) == Some(name))?;
        match format {
            Format::Text => {
                let text = outgoing.string(format)?;
                Some(wide(&text.replace("\r\n", "\n").replace('\n', "\r\n")))
            }
            Format::Url => outgoing.string(format).map(wide),
            Format::Html => outgoing.string(format).map(placed_html),
            Format::Files => Some(file_list(outgoing)),
            Format::Image => outgoing.png(),
            Format::Custom(name) => outgoing.custom(name).map(<[u8]>::to_vec),
            Format::Value(_) => None,
        }
    }
}

/// A medium that is released with this.
struct Medium(STGMEDIUM);

impl Drop for Medium {
    fn drop(&mut self) {
        unsafe { ReleaseStgMedium(&mut self.0) };
    }
}

fn copied(medium: &STGMEDIUM) -> Result<STGMEDIUM> {
    if medium.tymed == TYMED_HGLOBAL.0 as u32 {
        let bytes = from_memory(unsafe { medium.u.hGlobal });
        return to_memory(&bytes.ok_or(DV_E_FORMATETC)?);
    }
    if medium.tymed == TYMED_ISTREAM.0 as u32 {
        return Ok(STGMEDIUM {
            tymed: medium.tymed,
            u: STGMEDIUM_0 {
                pstm: unsafe { medium.u.pstm.clone() },
            },
            pUnkForRelease: ManuallyDrop::new(None),
        });
    }
    Err(DV_E_FORMATETC.into())
}

impl IDataObject_Impl for Offered_Impl {
    fn GetData(&self, wanted: *const FORMATETC) -> Result<STGMEDIUM> {
        let wanted = unsafe { &*wanted };
        let kept = self.kept.borrow();
        let mut kept = kept.iter();
        let kept = kept.find(|(format, medium)| {
            format.cfFormat == wanted.cfFormat && medium.0.tymed & wanted.tymed != 0
        });
        if let Some((_, medium)) = kept {
            return copied(&medium.0);
        }
        if wanted.tymed & TYMED_HGLOBAL.0 as u32 == 0 {
            return Err(DV_E_FORMATETC.into());
        }
        to_memory(&self.bytes(wanted.cfFormat).ok_or(DV_E_FORMATETC)?)
    }

    fn GetDataHere(&self, _: *const FORMATETC, _: *mut STGMEDIUM) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn QueryGetData(&self, wanted: *const FORMATETC) -> HRESULT {
        let wanted = unsafe { &*wanted };
        let kept = self.kept.borrow();
        let is_kept = |(format, medium): &(FORMATETC, Medium)| {
            format.cfFormat == wanted.cfFormat && medium.0.tymed & wanted.tymed != 0
        };
        let in_memory = wanted.tymed & TYMED_HGLOBAL.0 as u32 != 0;
        if kept.iter().any(is_kept) || in_memory && self.names().contains(&wanted.cfFormat) {
            S_OK
        } else {
            DV_E_FORMATETC
        }
    }

    fn GetCanonicalFormatEtc(&self, _: *const FORMATETC, to: *mut FORMATETC) -> HRESULT {
        unsafe { (*to).ptd = std::ptr::null_mut() };
        DATA_S_SAMEFORMATETC
    }

    fn SetData(&self, of: *const FORMATETC, medium: *const STGMEDIUM, gives: BOOL) -> Result<()> {
        let (of, medium) = unsafe { (*of, &*medium) };
        let medium = if gives.as_bool() {
            Medium(medium.clone())
        } else {
            Medium(copied(medium)?)
        };
        let mut kept = self.kept.borrow_mut();
        kept.retain(|(format, _)| format.cfFormat != of.cfFormat);
        kept.push((of, medium));
        Ok(())
    }

    fn EnumFormatEtc(&self, direction: u32) -> Result<IEnumFORMATETC> {
        if direction != DATADIR_GET.0 as u32 {
            return Err(E_NOTIMPL.into());
        }
        let mut formats: Vec<FORMATETC> = self.names().into_iter().map(described).collect();
        formats.extend(self.kept.borrow().iter().map(|(format, _)| *format));
        unsafe { SHCreateStdEnumFmtEtc(&formats) }
    }

    fn DAdvise(&self, _: *const FORMATETC, _: u32, _: Ref<IAdviseSink>) -> Result<u32> {
        Err(OLE_E_ADVISENOTSUPPORTED.into())
    }

    fn DUnadvise(&self, _: u32) -> Result<()> {
        Err(OLE_E_ADVISENOTSUPPORTED.into())
    }

    fn EnumDAdvise(&self) -> Result<IEnumSTATDATA> {
        Err(OLE_E_ADVISENOTSUPPORTED.into())
    }
}

/// Runs `work` again for a while when it fails, as another app may have the clipboard open for a
/// moment.
fn persistently<T>(what: &str, work: impl Fn() -> Result<T>) -> Option<T> {
    for _ in 1..TRIES {
        if let Ok(done) = work() {
            return Some(done);
        }
        thread::sleep(Duration::from_millis(5));
    }
    work()
        .inspect_err(|e| eprintln!("[lorius] {what}: {e}"))
        .ok()
}

pub(super) fn write_clipboard(outgoing: Outgoing) {
    let offer = outgoing.offer.clone();
    let data = Offered::object(outgoing);
    let set = || unsafe { OleSetClipboard(&data) };
    if persistently("writing the clipboard", set).is_some() {
        // What was there before may run code of its own as it goes.
        let old = WRITTEN.with_borrow_mut(|written| written.replace((data, offer)));
        drop(old);
    }
}

/// Leaves what is in the clipboard there as the app ends.
pub(super) fn stop() {
    let written = WRITTEN.with_borrow_mut(|written| written.take());
    if let Some((data, _)) = written
        && is_in_clipboard(&data)
        && let Err(e) = unsafe { OleFlushClipboard() }
    {
        eprintln!("[lorius] OleFlushClipboard: {e}");
    }
}

pub(super) struct Clipboard;

impl Clipboard {
    fn read<T>(&self, read: impl FnOnce(&Data) -> Option<T>) -> Option<T> {
        let get = || unsafe { OleGetClipboard() };
        let data = persistently("opening the clipboard", get)?;
        read(&Data { data, own: None })
    }
}

impl Board for Clipboard {
    fn own(&self) -> Option<DataOffer> {
        WRITTEN.with_borrow(|written| {
            let (data, offer) = written.as_ref()?;
            is_in_clipboard(data).then(|| offer.clone())
        })
    }

    fn has(&self, format: Format) -> bool {
        self.read(|data| data.has(format).then_some(())).is_some()
    }

    fn text(&self) -> Option<String> {
        self.read(Board::text)
    }

    fn url(&self) -> Option<String> {
        self.read(Board::url)
    }

    fn html(&self) -> Option<String> {
        self.read(Board::html)
    }

    fn files(&self) -> Option<Vec<PathBuf>> {
        self.read(Board::files)
    }

    fn image(&self) -> Option<Vec<u8>> {
        self.read(Board::image)
    }

    fn custom(&self, name: &'static str) -> Option<Vec<u8>> {
        self.read(|data| data.custom(name))
    }
}

fn is_in_clipboard(data: &IDataObject) -> bool {
    // The one of `windows` does not tell the code for no from that for yes: both are successes.
    windows_core::link!("ole32.dll" "system" fn OleIsCurrentClipboard(data: *mut c_void) -> HRESULT);
    unsafe { OleIsCurrentClipboard(data.as_raw()) == S_OK }
}

pub(super) struct Data {
    pub(super) data: IDataObject,
    pub(super) own: Option<DataOffer>,
}

impl Data {
    /// Whether another app keeps to itself what it is.
    pub(super) fn is_private(&self) -> bool {
        self.own.is_none() && self.holds(registered(PRIVATE))
    }

    fn holds(&self, name: u16) -> bool {
        unsafe { self.data.QueryGetData(&described(name)) == S_OK }
    }

    fn with<T>(&self, name: u16, read: impl FnOnce(HGLOBAL) -> Option<T>) -> Option<T> {
        if !self.holds(name) {
            return None;
        }
        let medium = unsafe { self.data.GetData(&described(name)) };
        let medium = medium.inspect_err(|e| eprintln!("[lorius] getting data: {e}"));
        let medium = Medium(medium.ok()?);
        read(unsafe { medium.0.u.hGlobal })
    }

    fn bytes(&self, name: u16) -> Option<Vec<u8>> {
        self.with(name, from_memory)
    }

    fn string(&self, format: Format) -> Option<String> {
        self.bytes(name_of(format)?).map(|bytes| narrow(&bytes))
    }
}

impl Board for Data {
    fn own(&self) -> Option<DataOffer> {
        self.own.clone()
    }

    fn has(&self, format: Format) -> bool {
        name_of(format).is_some_and(|name| self.holds(name))
            || format == Format::Image && self.holds(CF_DIB.0)
    }

    fn text(&self) -> Option<String> {
        self.string(Format::Text)
    }

    fn url(&self) -> Option<String> {
        self.string(Format::Url)
    }

    fn html(&self) -> Option<String> {
        self.bytes(name_of(Format::Html)?)
            .and_then(|bytes| html_in(&bytes))
    }

    fn files(&self) -> Option<Vec<PathBuf>> {
        self.with(CF_HDROP.0, |memory| {
            const ALL: u32 = u32::MAX;
            let list = HDROP(memory.0);
            let count = unsafe { DragQueryFileW(list, ALL, None) };
            let path = |at: u32| {
                let length = unsafe { DragQueryFileW(list, at, None) } as usize;
                let mut units = vec![0; length + 1];
                unsafe { DragQueryFileW(list, at, Some(&mut units)) };
                PathBuf::from(OsString::from_wide(&units[..length]))
            };
            Some((0..count).map(path).collect())
        })
    }

    fn image(&self) -> Option<Vec<u8>> {
        let png = self.bytes(name_of(Format::Image)?);
        png.or_else(|| bitmap_file(&self.bytes(CF_DIB.0)?))
    }

    fn custom(&self, name: &'static str) -> Option<Vec<u8>> {
        self.bytes(name_of(Format::Custom(name))?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image::decode::Decoders;
    use std::path::Path;

    fn data(offer: DataOffer) -> Data {
        let outgoing = Outgoing {
            offer,
            decoders: Decoders::default(),
        };
        Data {
            data: Offered::object(outgoing),
            own: None,
        }
    }

    #[test]
    fn data_comes_back_as_it_was_given() {
        let paths = [r"C:\a b.txt", r"C:\ü\c"].map(Path::new);
        let data = data(
            DataOffer::new()
                .text("one\ntwo")
                .url("https://example.com/ü")
                .html("<b>ü</b>")
                .files(paths.map(Into::into))
                .custom("com.example.lorius", [1, 2, 3]),
        );
        assert_eq!(data.text().as_deref(), Some("one\r\ntwo"));
        assert_eq!(data.url().as_deref(), Some("https://example.com/ü"));
        assert_eq!(data.html().as_deref(), Some("<b>ü</b>"));
        assert_eq!(data.files().unwrap(), paths);
        assert_eq!(data.custom("com.example.lorius"), Some(vec![1, 2, 3]));
        assert!(!data.has(Format::Image) && data.image().is_none());
        assert!(data.custom("com.example.other").is_none());
    }

    #[test]
    fn what_is_private_is_so_only_to_other_apps() {
        let offer = DataOffer::new().value(1);
        let mut data = data(offer.clone());
        assert!(!data.is_private());
        mark_private(&data.data).unwrap();
        assert!(data.is_private());
        data.own = Some(offer);
        assert!(!data.is_private());
    }

    #[test]
    fn a_bitmap_is_a_file_with_its_pixels_after_all_else() {
        let mut bytes = vec![0; 40 + 4];
        bytes[0] = 40;
        bytes[14] = 32;
        let file = bitmap_file(&bytes).unwrap();
        assert_eq!((&file[..2], file[10], file.len()), (&b"BM"[..], 54, 58));
    }
}
