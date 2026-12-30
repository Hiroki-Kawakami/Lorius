/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Data in the pasteboards of the system, for the clipboard and for drags.

use std::cell::RefCell;
use std::path::PathBuf;

use objc2::rc::Retained;
use objc2::runtime::{NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{AnyThread, DefinedClass, define_class, msg_send};
use objc2_app_kit::{
    NSPasteboard, NSPasteboardItem, NSPasteboardItemDataProvider, NSPasteboardType,
    NSPasteboardTypeFileURL, NSPasteboardTypeHTML, NSPasteboardTypePNG, NSPasteboardTypeString,
    NSPasteboardTypeTIFF, NSPasteboardTypeURL, NSPasteboardWriting,
};
use objc2_foundation::{NSArray, NSData, NSString, NSURL};

use crate::core::transfer::{DataOffer, Format, Outgoing};
use crate::platform::Board;

/// Of pictures that are taken as they are, the best first.
pub(super) const PICTURES: [&str; 5] = [
    "public.png",
    "public.jpeg",
    "public.heic",
    "org.webmproject.webp",
    "com.compuserve.gif",
];

struct Written {
    board: Retained<NSString>,
    /// What the board counted once it was written.
    count: isize,
    offer: DataOffer,
}

thread_local! {
    /// What this app put in pasteboards last.
    static WRITTEN: RefCell<Vec<Written>> = const { RefCell::new(Vec::new()) };
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and the class does not implement Drop.
    #[unsafe(super = NSObject)]
    #[ivars = Outgoing]
    struct Provider;

    unsafe impl NSObjectProtocol for Provider {}

    unsafe impl NSPasteboardItemDataProvider for Provider {
        #[unsafe(method(pasteboard:item:provideDataForType:))]
        fn provide(
            &self,
            _: Option<&NSPasteboard>,
            item: &NSPasteboardItem,
            kind: &NSPasteboardType,
        ) {
            let outgoing = self.ivars();
            let format = outgoing
                .formats()
                .into_iter()
                .find(|format| *type_of(*format) == *kind);
            let bytes = match format {
                Some(Format::Image) => outgoing.png(),
                Some(Format::Custom(name)) => outgoing.custom(name).map(<[u8]>::to_vec),
                _ => None,
            };
            if let Some(bytes) = bytes {
                item.setData_forType(&NSData::from_vec(bytes), kind);
            }
        }
    }
);

fn type_of(format: Format) -> Retained<NSString> {
    let known = unsafe {
        match format {
            Format::Text => NSPasteboardTypeString,
            Format::Url => NSPasteboardTypeURL,
            Format::Files => NSPasteboardTypeFileURL,
            Format::Image => NSPasteboardTypePNG,
            Format::Html => NSPasteboardTypeHTML,
            Format::Custom(name) => return NSString::from_str(name),
            Format::Value(_) => return NSString::new(),
        }
    };
    NSString::from_str(&known.to_string())
}

/// `outgoing` as the system carries it: files are one item each, with all else in the first.
pub(super) fn items(outgoing: &Outgoing) -> Vec<Retained<NSPasteboardItem>> {
    let first = NSPasteboardItem::new();
    let mut later = Vec::new();
    let mut rest = Vec::new();
    for format in outgoing.formats() {
        let kind = type_of(format);
        match format {
            Format::Image | Format::Custom(_) => later.push(kind),
            Format::Files => {
                let paths = outgoing.files().iter().filter_map(|file| file.path());
                let urls = paths.filter_map(NSURL::from_file_path);
                for (at, url) in urls.filter_map(|url| url.absoluteString()).enumerate() {
                    if at == 0 {
                        first.setString_forType(&url, &kind);
                    } else {
                        let item = NSPasteboardItem::new();
                        item.setString_forType(&url, &kind);
                        rest.push(item);
                    }
                }
            }
            _ => {
                if let Some(text) = outgoing.string(format) {
                    first.setString_forType(&NSString::from_str(text), &kind);
                }
            }
        }
    }
    if !later.is_empty() {
        let provider = Provider::alloc().set_ivars(outgoing.clone());
        let provider: Retained<Provider> = unsafe { msg_send![super(provider), init] };
        let provider = ProtocolObject::from_ref(&*provider);
        first.setDataProvider_forTypes(provider, &NSArray::from_retained_slice(&later));
    }
    let mut items = vec![first];
    items.append(&mut rest);
    items
}

/// Remembers that `offer` is what is in `board` now.
pub(super) fn remember(board: &NSPasteboard, offer: DataOffer) {
    let name = board.name();
    let written = Written {
        count: board.changeCount(),
        board: name,
        offer,
    };
    WRITTEN.with_borrow_mut(|all| {
        all.retain(|other| other.board != written.board);
        all.push(written);
    });
}

pub(super) fn write(board: &NSPasteboard, outgoing: &Outgoing) {
    board.clearContents();
    let items = items(outgoing);
    let items: Vec<_> = items
        .iter()
        .map(|item| ProtocolObject::<dyn NSPasteboardWriting>::from_ref(&**item))
        .collect();
    if !outgoing.formats().is_empty() && !board.writeObjects(&NSArray::from_slice(&items)) {
        eprintln!("[lorius] the pasteboard did not take what was copied");
    }
    remember(board, outgoing.offer.clone());
}

pub(super) struct Pasteboard(pub(super) Retained<NSPasteboard>);

impl Pasteboard {
    fn holds(&self, kind: &NSString) -> bool {
        let kinds = self.0.types();
        kinds.is_some_and(|kinds| kinds.iter().any(|other| *other == *kind))
    }

    fn string(&self, format: Format) -> Option<String> {
        let text = self.0.stringForType(&type_of(format))?;
        Some(text.to_string())
    }

    fn bytes(&self, kind: &NSString) -> Option<Vec<u8>> {
        Some(self.0.dataForType(kind)?.to_vec())
    }
}

impl Board for Pasteboard {
    fn own(&self) -> Option<DataOffer> {
        let (name, count) = (self.0.name(), self.0.changeCount());
        WRITTEN.with_borrow(|all| {
            let mut all = all.iter();
            let written = all.find(|written| written.board == name && written.count == count);
            written.map(|written| written.offer.clone())
        })
    }

    fn has(&self, format: Format) -> bool {
        self.holds(&type_of(format))
            || format == Format::Image
                && (self.holds(unsafe { NSPasteboardTypeTIFF })
                    || PICTURES
                        .iter()
                        .any(|kind| self.holds(&NSString::from_str(kind))))
    }

    fn text(&self) -> Option<String> {
        self.string(Format::Text)
    }

    fn url(&self) -> Option<String> {
        self.string(Format::Url)
    }

    fn html(&self) -> Option<String> {
        self.string(Format::Html)
    }

    fn files(&self) -> Option<Vec<PathBuf>> {
        let kind = type_of(Format::Files);
        let items = self.0.pasteboardItems()?;
        let urls = items.iter().filter_map(|item| item.stringForType(&kind));
        // Those of files may name them by number.
        let paths = urls.filter_map(|url| NSURL::URLWithString(&url)?.to_file_path());
        let paths: Vec<_> = paths.collect();
        (!paths.is_empty()).then_some(paths)
    }

    fn image(&self) -> Option<Vec<u8>> {
        let mut kinds = PICTURES.iter().map(|kind| NSString::from_str(kind));
        kinds
            .find_map(|kind| self.bytes(&kind))
            .or_else(|| self.bytes(unsafe { NSPasteboardTypeTIFF }))
    }

    fn custom(&self, name: &'static str) -> Option<Vec<u8>> {
        self.bytes(&NSString::from_str(name))
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use lorius_gfx::Alpha;

    use super::*;
    use crate::image::Image;
    use crate::image::decode::Decoders;
    use crate::image::pixels::{PixelFormat, Pixels, Plane};

    fn outgoing(offer: DataOffer) -> Outgoing {
        Outgoing {
            offer,
            decoders: Decoders::default(),
        }
    }

    #[test]
    fn data_comes_back_as_it_was_given() {
        // Not the clipboard of who runs the test.
        let board = Pasteboard(NSPasteboard::pasteboardWithUniqueName());
        let paths = ["/tmp/a b.txt", "/tmp/c%d"].map(Path::new);
        let pixels = Pixels {
            format: PixelFormat::Rgba8,
            alpha: Alpha::Straight,
            width: 1,
            height: 1,
            planes: vec![Plane {
                data: vec![255, 0, 0, 255],
                bytes_per_row: 4,
            }],
        };
        let offer = DataOffer::new()
            .value(7)
            .text("one\ntwo")
            .url("https://example.com/a")
            .html("<b>ü</b>")
            .files(paths.map(Into::into))
            .image(Image::pixels(pixels))
            .custom("com.example.lorius", [1, 2, 3]);
        write(&board.0, &outgoing(offer));
        assert_eq!(board.text().as_deref(), Some("one\ntwo"));
        assert_eq!(board.url().as_deref(), Some("https://example.com/a"));
        assert_eq!(board.html().as_deref(), Some("<b>ü</b>"));
        assert_eq!(board.files().unwrap(), paths);
        assert!(board.image().unwrap().starts_with(b"\x89PNG"));
        assert_eq!(board.custom("com.example.lorius"), Some(vec![1, 2, 3]));
        assert!(!board.has(Format::Custom("com.example.other")));
        assert!(board.own().is_some());

        board.0.clearContents();
        assert!(board.own().is_none() && !board.has(Format::Text));
    }
}
