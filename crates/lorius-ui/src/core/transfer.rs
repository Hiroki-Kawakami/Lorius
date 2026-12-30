/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Data that goes from one place to another, by copying or dragging, in several formats at once.

use std::any::{Any, TypeId};
use std::cell::LazyCell;
use std::io;
use std::rc::Rc;

use crate::core::component::EventCx;
use crate::core::tree::Tree;
use crate::files::FileHandle;
use crate::files::work::Ask;
use crate::image::Image;
use crate::image::decode::Decoders;
use crate::platform::Board;

pub(crate) type PasteHandler = Rc<dyn Fn(&DataReceived, &mut EventCx)>;

/// A form that data comes in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Format {
    Text,
    Url,
    Files,
    Image,
    Html,
    /// Bytes under a name of the app's own, such as `com.example.clip`.
    Custom(&'static str),
    /// A value of a type, inside the app only; made by [`value`](Self::value).
    Value(TypeId),
}

impl Format {
    pub fn value<T: 'static>() -> Self {
        Self::Value(TypeId::of::<T>())
    }
}

type Lazy<T> = Rc<LazyCell<T, Box<dyn FnOnce() -> T>>>;

fn lazy<T>(make: impl FnOnce() -> T + 'static) -> Lazy<T> {
    Rc::new(LazyCell::new(Box::new(make)))
}

#[derive(Clone)]
enum Content {
    Text(Rc<str>),
    Url(Rc<str>),
    Files(Rc<[FileHandle]>),
    Image(Lazy<Image>),
    Html(Rc<str>),
    Custom(&'static str, Lazy<Vec<u8>>),
    Value(Rc<dyn Any>),
}

impl Content {
    fn format(&self) -> Format {
        match self {
            Self::Text(_) => Format::Text,
            Self::Url(_) => Format::Url,
            Self::Files(_) => Format::Files,
            Self::Image(_) => Format::Image,
            Self::Html(_) => Format::Html,
            Self::Custom(name, _) => Format::Custom(name),
            Self::Value(value) => Format::Value((**value).type_id()),
        }
    }
}

/// One thing in one or more formats, to copy with [`EventCx::copy`] or to drag. Those that say
/// the most go first: others may take the first they know. Of each format there is one, the last
/// that was set. A clone shares what is in it.
#[derive(Clone, Default)]
pub struct DataOffer {
    contents: Vec<Content>,
    /// Dragging it can copy it.
    pub(crate) copyable: bool,
}

impl DataOffer {
    pub fn new() -> Self {
        Self::default()
    }

    fn with(mut self, content: Content) -> Self {
        let format = content.format();
        let mut contents = self.contents.iter_mut();
        match contents.find(|other| other.format() == format) {
            Some(other) => *other = content,
            None => self.contents.push(content),
        }
        self
    }

    /// A value as it is, which other apps do not get.
    pub fn value<T: 'static>(self, value: T) -> Self {
        self.with(Content::Value(Rc::new(value)))
    }

    pub fn text(self, text: impl Into<String>) -> Self {
        self.with(Content::Text(text.into().into()))
    }

    pub fn url(self, url: impl Into<String>) -> Self {
        self.with(Content::Url(url.into().into()))
    }

    /// Files and folders that are there.
    pub fn files(self, files: impl IntoIterator<Item = FileHandle>) -> Self {
        self.with(Content::Files(files.into_iter().collect()))
    }

    pub fn image(self, image: Image) -> Self {
        self.image_with(move || image)
    }

    /// Makes the image only once something asks for it.
    pub fn image_with(self, make: impl FnOnce() -> Image + 'static) -> Self {
        self.with(Content::Image(lazy(make)))
    }

    /// A piece of HTML, in UTF-8 and without what is around the body.
    pub fn html(self, html: impl Into<String>) -> Self {
        self.with(Content::Html(html.into().into()))
    }

    /// Bytes for apps that know `name`, such as another one that runs of this.
    pub fn custom(self, name: &'static str, bytes: impl Into<Vec<u8>>) -> Self {
        let bytes = bytes.into();
        self.custom_with(name, move || bytes)
    }

    /// Makes the bytes only once something asks for them.
    pub fn custom_with(self, name: &'static str, make: impl FnOnce() -> Vec<u8> + 'static) -> Self {
        self.with(Content::Custom(name, lazy(make)))
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.contents.is_empty()
    }

    fn get(&self, format: Format) -> Option<&Content> {
        let mut contents = self.contents.iter();
        contents.find(|content| content.format() == format)
    }
}

impl From<String> for DataOffer {
    fn from(text: String) -> Self {
        Self::new().text(text)
    }
}

impl From<&String> for DataOffer {
    fn from(text: &String) -> Self {
        Self::new().text(text)
    }
}

impl From<&str> for DataOffer {
    fn from(text: &str) -> Self {
        Self::new().text(text)
    }
}

/// An offer on its way to other apps, which may ask for what is in it at any time.
#[derive(Clone)]
pub(crate) struct Outgoing {
    pub(crate) offer: DataOffer,
    pub(crate) decoders: Decoders,
}

impl Outgoing {
    /// Whether other apps can get nothing of it.
    pub(crate) fn is_private(&self) -> bool {
        self.formats().is_empty()
    }

    /// Those that other apps can get, in their order.
    pub(crate) fn formats(&self) -> Vec<Format> {
        let formats = self.offer.contents.iter().map(Content::format);
        formats
            .filter(|format| !matches!(format, Format::Value(_)))
            .collect()
    }

    /// What there is as `format`: text, a URL or HTML.
    pub(crate) fn string(&self, format: Format) -> Option<&str> {
        match self.offer.get(format)? {
            Content::Text(text) | Content::Url(text) | Content::Html(text) => Some(text),
            _ => None,
        }
    }

    pub(crate) fn files(&self) -> &[FileHandle] {
        match self.offer.get(Format::Files) {
            Some(Content::Files(files)) => files,
            _ => &[],
        }
    }

    pub(crate) fn png(&self) -> Option<Vec<u8>> {
        let Some(Content::Image(image)) = self.offer.get(Format::Image) else {
            return None;
        };
        let png = image.png(&self.decoders);
        png.inspect_err(|e| eprintln!("[lorius] an image for another app: {e}"))
            .ok()
    }

    /// The width and height of the image in pixels, and those as BGRA, premultiplied.
    #[cfg(windows)]
    pub(crate) fn pixels(&self) -> Option<(u32, u32, Vec<u8>)> {
        let Some(Content::Image(image)) = self.offer.get(Format::Image) else {
            return None;
        };
        let pixels = image.bitmap(&self.decoders);
        pixels
            .inspect_err(|e| eprintln!("[lorius] an image for another app: {e}"))
            .ok()
    }

    pub(crate) fn custom(&self, name: &'static str) -> Option<&[u8]> {
        match self.offer.get(Format::Custom(name))? {
            Content::Custom(_, bytes) => Some(bytes),
            _ => None,
        }
    }
}

/// What was pasted or dropped, from this app or another, in the formats it has.
pub struct DataReceived {
    own: Option<DataOffer>,
    board: Option<Rc<dyn Board>>,
}

impl DataReceived {
    pub(crate) fn on_board(board: &Rc<dyn Board>) -> Self {
        Self {
            own: board.own(),
            board: Some(Rc::clone(board)),
        }
    }

    pub(crate) fn own_offer(offer: DataOffer) -> Self {
        Self {
            own: Some(offer),
            board: None,
        }
    }

    pub(crate) fn own(&self) -> Option<&DataOffer> {
        self.own.as_ref()
    }

    pub fn has(&self, format: Format) -> bool {
        match &self.own {
            Some(offer) => offer.get(format).is_some(),
            None => self.board.as_ref().is_some_and(|board| board.has(format)),
        }
    }

    /// `own` or `other`, by where it is from.
    fn read<T>(
        &self,
        format: Format,
        own: impl FnOnce(&Content) -> Option<T>,
        other: impl FnOnce(&dyn Board) -> Option<T>,
    ) -> Option<T> {
        match &self.own {
            Some(offer) => offer.get(format).and_then(own),
            None => self.board.as_deref().and_then(other),
        }
    }

    /// The value of that type, if it is from this app and has one.
    pub fn value<T: 'static>(&self) -> Option<&T> {
        match self.own.as_ref()?.get(Format::value::<T>())? {
            Content::Value(value) => value.downcast_ref(),
            _ => None,
        }
    }

    /// `None` where it has none, or where the system does not tell before it is dropped.
    pub fn text(&self) -> Option<String> {
        self.read(Format::Text, string, |board| board.text())
    }

    /// `None` in the same cases as [`text`](Self::text).
    pub fn url(&self) -> Option<String> {
        self.read(Format::Url, string, |board| board.url())
    }

    /// `None` in the same cases as [`text`](Self::text).
    pub fn files(&self) -> Option<Vec<FileHandle>> {
        let own = |content: &Content| match content {
            Content::Files(files) => Some(files.to_vec()),
            _ => None,
        };
        self.read(Format::Files, own, |board| {
            let paths = board.files()?;
            Some(paths.into_iter().map(FileHandle::from).collect())
        })
    }

    /// Hands the image to `then`. It fails if there is none.
    pub fn image(
        &self,
        cx: &mut EventCx,
        then: impl FnOnce(io::Result<Image>, &mut EventCx) + 'static,
    ) {
        let own = |content: &Content| match content {
            Content::Image(image) => Some(Image::clone(image)),
            _ => None,
        };
        let image = self.read(Format::Image, own, |board| {
            board.image().map(Image::encoded)
        });
        hand(image, cx, then);
    }

    /// Hands the HTML to `then`. It fails if there is none.
    pub fn html(
        &self,
        cx: &mut EventCx,
        then: impl FnOnce(io::Result<String>, &mut EventCx) + 'static,
    ) {
        let html = self.read(Format::Html, string, |board| board.html());
        hand(html, cx, then);
    }

    /// Hands the bytes under `name` to `then`. It fails if there are none.
    pub fn custom(
        &self,
        name: &'static str,
        cx: &mut EventCx,
        then: impl FnOnce(io::Result<Vec<u8>>, &mut EventCx) + 'static,
    ) {
        let own = |content: &Content| match content {
            Content::Custom(_, bytes) => Some(bytes.to_vec()),
            _ => None,
        };
        let bytes = self.read(Format::Custom(name), own, |board| board.custom(name));
        hand(bytes, cx, then);
    }
}

impl Tree {
    fn pastes(&self, index: usize, data: &DataReceived) -> Option<PasteHandler> {
        if !self.is_live(index) || self.node(index).is_disabled() {
            return None;
        }
        let (formats, handler) = self.node(index).on.on_paste.as_ref()?;
        let takes = formats.iter().any(|&format| data.has(format));
        takes.then(|| Rc::clone(handler))
    }

    /// Whether something on `path` would take what is in the clipboard now.
    pub(crate) fn can_paste(&self, path: &[usize]) -> bool {
        self.clipboard.as_ref().is_some_and(|clipboard| {
            let data = DataReceived::on_board(clipboard);
            path.iter()
                .any(|&index| self.pastes(index, &data).is_some())
        })
    }

    /// Has the nodes of `path` get what is in the clipboard, from its end on. Returns whether any
    /// may take it.
    pub(crate) fn ask_to_paste(&self, path: &[usize]) -> bool {
        let ends_in_field = path.last().is_some_and(|&last| self.is_field(last));
        let takes = |&index: &usize| self.is_live(index) && self.node(index).on.on_paste.is_some();
        if !ends_in_field && !path.iter().any(takes) {
            return false;
        }
        *self.requests.paste.borrow_mut() = Some(path.to_vec());
        true
    }

    pub(crate) fn paste(&mut self, path: &[usize], data: &DataReceived, cx: &mut EventCx) {
        for (at, &index) in path.iter().enumerate().rev() {
            if let Some(handler) = self.pastes(index, data) {
                cx.from = Some(index);
                handler(data, cx);
                self.follow(cx);
                return;
            }
            if at + 1 == path.len()
                && self.is_field(index)
                && let Some(text) = data.text()
            {
                self.paste_text(index, &text, cx);
                return;
            }
        }
    }
}

fn string(content: &Content) -> Option<String> {
    match content {
        Content::Text(text) | Content::Url(text) | Content::Html(text) => Some(text.to_string()),
        _ => None,
    }
}

fn hand<T: Send + 'static>(
    found: Option<T>,
    cx: &mut EventCx,
    then: impl FnOnce(io::Result<T>, &mut EventCx) + 'static,
) {
    let found = found.ok_or_else(|| io::ErrorKind::NotFound.into());
    cx.files.push(Ask::new(Vec::new(), false, || found, then));
}
