//! Pictures and PDFs: small previews, reading text out of them, and making new ones. All of it runs on
//! this Mac and off the main thread.
use crate::sys::need;
use crate::util::{log, out_dir, tool};
use magpie_core::engine::{texts_of, Job, Made};
use magpie_core::library::full_text;
use magpie_core::model::*;
use magpie_core::store::Store;
use magpie_core::transforms::{run_text, Action};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::AllocAnyThread;
use objc2_app_kit::*;
use objc2_core_foundation::{CFBoolean, CFData, CFDictionary, CFNumber, CFRetained, CFType};
use objc2_core_graphics::CGImage;
use objc2_foundation::*;
use objc2_image_io::*;
use objc2_pdf_kit::*;
use objc2_vision::*;
use std::path::{Path, PathBuf};

// ---- pictures ------------------------------------------------------------------------------------

fn source(data: &[u8]) -> Option<CFRetained<CGImageSource>> {
    let d = CFData::from_bytes(data);
    let s = unsafe { CGImageSource::with_data(&d, None) }?;
    (unsafe { s.count() } > 0).then_some(s)
}

/// Width and height without unpacking the whole picture.
pub fn pixel_size(data: &[u8]) -> Option<(u32, u32)> {
    let s = source(data)?;
    let p = unsafe { s.properties_at_index(0, None) }?;
    let get = |k| {
        let v = unsafe { p.value(k as *const _ as *const _) };
        let v = unsafe { (v as *const CFNumber).as_ref() }?;
        v.as_i64()
    };
    let (w, h) = unsafe { (get(kCGImagePropertyPixelWidth)?, get(kCGImagePropertyPixelHeight)?) };
    let turned = unsafe { get(kCGImagePropertyOrientation) }.is_some_and(|o| o >= 5);
    let (w, h) = if turned { (h, w) } else { (w, h) };
    (w > 0 && h > 0).then_some((w as u32, h as u32))
}

/// A copy no longer than `max` on its long side. Never makes a picture larger.
pub fn shrink(data: &[u8], max: u32) -> Option<CFRetained<CGImage>> {
    let s = source(data)?;
    let max = max.min(pixel_size(data).map_or(max, |(w, h)| w.max(h)));
    let yes = CFBoolean::new(true);
    let n = CFNumber::new_i64(max as i64);
    let keys: [&CFType; 3] = unsafe { [kCGImageSourceCreateThumbnailFromImageAlways, kCGImageSourceCreateThumbnailWithTransform, kCGImageSourceThumbnailMaxPixelSize] };
    let vals: [&CFType; 3] = [yes, yes, &n];
    let d = CFDictionary::<CFType, CFType>::from_slices(&keys, &vals);
    unsafe { s.thumbnail_at_index(0, Some(d.as_opaque())) }
}

pub fn encode(img: &CGImage, kind: NSBitmapImageFileType, quality: f64) -> Option<Vec<u8>> {
    let rep = NSBitmapImageRep::initWithCGImage(NSBitmapImageRep::alloc(), img);
    encode_rep(&rep, kind, quality)
}

fn encode_rep(rep: &NSBitmapImageRep, kind: NSBitmapImageFileType, quality: f64) -> Option<Vec<u8>> {
    let q = NSNumber::new_f64(quality);
    let q: &AnyObject = &q;
    let props = unsafe { NSDictionary::from_slices(&[NSImageCompressionFactor], &[q]) };
    unsafe { rep.representationUsingType_properties(kind, &props) }.map(|d| d.to_vec())
}

pub fn thumb(data: &[u8]) -> Option<Vec<u8>> {
    encode(&*shrink(data, 128)?, NSBitmapImageFileType::PNG, 1.0)
}

/// Any picture the Mac can read, as PNG.
pub fn to_png(data: &[u8]) -> Option<Vec<u8>> {
    let d = NSData::with_bytes(data);
    let rep = NSBitmapImageRep::imageRepWithData(&d)?;
    encode_rep(&rep, NSBitmapImageFileType::PNG, 1.0)
}

pub fn to_tiff(data: &[u8]) -> Option<Vec<u8>> {
    let d = NSData::with_bytes(data);
    let rep = NSBitmapImageRep::imageRepWithData(&d)?;
    rep.TIFFRepresentationUsingCompression_factor(NSTIFFCompression::LZW, 0.0).map(|d| d.to_vec())
}

/// JPEG has no see-through parts, so those are put on white first.
fn to_jpeg(data: &[u8]) -> Option<Vec<u8>> {
    let (w, h) = pixel_size(data)?;
    let cg = shrink(data, w.max(h))?;
    let img = NSImage::initWithCGImage_size(NSImage::alloc(), &cg, NSSize::new(w as f64, h as f64));
    let rep = drawn(w, h, &|r| {
        NSColor::whiteColor().setFill();
        NSBezierPath::fillRect(r);
        img.drawInRect(r);
    })?;
    encode_rep(&rep, NSBitmapImageFileType::JPEG, 0.82)
}

/// Draws into a new picture of this many pixels.
pub fn drawn(w: u32, h: u32, f: &dyn Fn(NSRect)) -> Option<Retained<NSBitmapImageRep>> {
    let rep = unsafe {
        NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
            NSBitmapImageRep::alloc(), std::ptr::null_mut(), w as isize, h as isize, 8, 4, true, false, NSDeviceRGBColorSpace, 0, 0,
        )
    }?;
    let ctx = NSGraphicsContext::graphicsContextWithBitmapImageRep(&rep)?;
    NSGraphicsContext::saveGraphicsState_class();
    NSGraphicsContext::setCurrentContext(Some(&ctx));
    f(NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(w as f64, h as f64)));
    ctx.flushGraphics();
    NSGraphicsContext::restoreGraphicsState_class();
    Some(rep)
}

// ---- text in pictures -------------------------------------------------------------------------------

/// Reads the words in a picture. macOS loads a great deal of memory for this and never gives it back, so a
/// second Magpie does it, unseen, and is gone again when it is done. `calm`: nobody is waiting for it.
pub fn read_picture(data: &[u8], calm: bool) -> Result<String, String> {
    let how = if calm { READ_CALMLY } else { READ };
    let Some(out) = helper(how, data) else {
        log("the picture reader did not answer, reading it here");
        return read_here(data);
    };
    match out.split_once('\n') {
        Some(("ok", t)) => Ok(t.trim_end_matches('\n').to_string()),
        Some((_, e)) => Err(e.trim().to_string()),
        None => Err("The text could not be read".into()),
    }
}

pub const READ: &str = "--read-picture";
pub const READ_CALMLY: &str = "--read-picture-calmly";
pub const LANGUAGES: &str = "--reading-languages";

fn helper(what: &str, data: &[u8]) -> Option<String> {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let mut c = Command::new(std::env::current_exe().ok()?).arg(what).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    // It takes everything in before it says a word, so neither can end up waiting for the other.
    let sent = c.stdin.take().is_some_and(|mut p| p.write_all(data).is_ok());
    let o = c.wait_with_output().ok()?;
    (sent && o.status.success()).then(|| String::from_utf8_lossy(&o.stdout).into_owned())
}

/// The second Magpie's whole life. True when that is what this one was started for.
pub fn helped(args: &[String]) -> bool {
    use std::io::{Read, Write};
    let what = args.first().map(String::as_str).unwrap_or("");
    if !matches!(what, READ | READ_CALMLY | LANGUAGES) {
        return false;
    }
    if what == READ_CALMLY {
        crate::sys::go_calmly();
    }
    // It must never outstay its use, whatever goes wrong.
    std::thread::spawn(|| {
        std::thread::sleep(std::time::Duration::from_secs(90));
        std::process::exit(3);
    });
    let out = objc2::rc::autoreleasepool(|_| {
        if what == LANGUAGES {
            return languages_here().map_or("no".into(), |(n, bn)| format!("{n} {bn}"));
        }
        let mut d = vec![];
        let _ = std::io::stdin().read_to_end(&mut d);
        match crate::util::guard("reading a picture", || read_here(&d)) {
            Some(Ok(t)) => format!("ok\n{t}"),
            Some(Err(e)) => format!("no\n{e}"),
            None => "no\nThe text could not be read".into(),
        }
    });
    let _ = std::io::stdout().write_all(out.as_bytes());
    let _ = std::io::stdout().flush();
    true
}

fn read_here(data: &[u8]) -> Result<String, String> {
    if !need("Vision") {
        return Err("This Mac could not start text reading".into());
    }
    let req = VNRecognizeTextRequest::new();
    req.setRecognitionLevel(VNRequestTextRecognitionLevel::Accurate);
    req.setUsesLanguageCorrection(true);
    req.setAutomaticallyDetectsLanguage(true);
    let d = NSData::with_bytes(data);
    let h = VNImageRequestHandler::initWithData_options(VNImageRequestHandler::alloc(), &d, &NSDictionary::new());
    let as_req: Retained<VNRequest> = Retained::into_super(Retained::into_super(req.clone()));
    h.performRequests_error(&NSArray::from_retained_slice(&[as_req])).map_err(|e| e.localizedDescription().to_string())?;
    let mut lines = vec![];
    if let Some(r) = req.results() {
        for o in r.iter() {
            if let Some(c) = o.topCandidates(1).firstObject() {
                lines.push(c.string().to_string());
            }
        }
    }
    Ok(lines.join("\n"))
}

/// How many languages this Mac reads in pictures, and whether Bangla is one of them.
pub fn reading_languages() -> Option<(usize, bool)> {
    let out = helper(LANGUAGES, b"")?;
    let (n, bn) = out.trim().split_once(' ')?;
    Some((n.parse().ok()?, bn == "true"))
}

fn languages_here() -> Option<(usize, bool)> {
    if !need("Vision") {
        return None;
    }
    let req = VNRecognizeTextRequest::new();
    req.setRecognitionLevel(VNRequestTextRecognitionLevel::Accurate);
    let l = unsafe { req.supportedRecognitionLanguagesAndReturnError() }.ok()?;
    Some((l.len(), l.iter().any(|s| s.to_string().starts_with("bn"))))
}

// ---- PDFs ----------------------------------------------------------------------------------------------

pub fn pdf(data: &[u8]) -> Option<Retained<PDFDocument>> {
    if !need("PDFKit") {
        return None;
    }
    unsafe { PDFDocument::initWithData(PDFDocument::alloc(), &NSData::with_bytes(data)) }
}

pub fn pdf_pages(data: &[u8]) -> Option<u32> {
    pdf(data).map(|d| unsafe { d.pageCount() } as u32).filter(|n| *n > 0)
}

/// One page as a picture whose long side is about `max` pixels.
pub fn pdf_page_image(doc: &PDFDocument, n: usize, max: f64) -> Option<Vec<u8>> {
    unsafe {
        let page = doc.pageAtIndex(n)?;
        let b = page.boundsForBox(PDFDisplayBox::MediaBox).size;
        let k = max / b.width.max(b.height).max(1.0);
        let img = page.thumbnailOfSize_forBox(NSSize::new(b.width * k, b.height * k), PDFDisplayBox::MediaBox);
        let tiff = img.TIFFRepresentation()?;
        let rep = NSBitmapImageRep::imageRepWithData(&tiff)?;
        encode_rep(&rep, NSBitmapImageFileType::PNG, 1.0)
    }
}

fn read_pdf(data: &[u8]) -> Result<String, String> {
    let doc = pdf(data).ok_or("This PDF could not be opened")?;
    if unsafe { doc.isLocked() } {
        return Err("This PDF is locked with a password".into());
    }
    let t = unsafe { doc.string() }.map(|s| s.to_string()).unwrap_or_default();
    if !t.trim().is_empty() {
        return Ok(t);
    }
    // A scan has no text of its own, so read its pages as pictures.
    let mut out = vec![];
    for n in 0..unsafe { doc.pageCount() }.min(10) {
        if let Some(img) = pdf_page_image(&doc, n, 2200.0) {
            out.push(read_picture(&img, false)?);
        }
    }
    Ok(out.join("\n\n"))
}

fn pick_pages(data: &[u8], pages: &[u32]) -> Option<Vec<u8>> {
    let doc = pdf(data)?;
    unsafe {
        let new = PDFDocument::new();
        for n in pages {
            let p = doc.pageAtIndex(*n as usize - 1)?;
            new.insertPage_atIndex(&p.copy(), new.pageCount());
        }
        new.dataRepresentation().map(|d| d.to_vec())
    }
}

fn add_to(new: &PDFDocument, data: &[u8], is_pdf: bool) -> Option<()> {
    unsafe {
        if is_pdf {
            let doc = pdf(data)?;
            for n in 0..doc.pageCount() {
                new.insertPage_atIndex(&doc.pageAtIndex(n)?.copy(), new.pageCount());
            }
        } else {
            let img = NSImage::initWithData(NSImage::alloc(), &NSData::with_bytes(data))?;
            let page = PDFPage::initWithImage(PDFPage::alloc(), &img)?;
            new.insertPage_atIndex(&page, new.pageCount());
        }
    }
    Some(())
}

// ---- entries --------------------------------------------------------------------------------------------

/// The bytes behind an entry's picture or PDF, from the history or from the file it points to.
pub fn bytes_of(it: &Item, store: &Store) -> Option<Vec<u8>> {
    if it.files.len() == 1 {
        let p = Path::new(&it.files[0]);
        if std::fs::metadata(p).ok()?.len() > 300_000_000 {
            return None;
        }
        return std::fs::read(p).ok();
    }
    store.get(it.reps.first()?.blob).ok()
}

fn is_pdf(it: &Item) -> bool {
    it.kind == Kind::Pdf || it.is_pdf_file()
}

/// A drawing of the entry for the large view, at most `max` pixels long.
pub fn large(it: &Item, store: &Store, max: u32) -> Option<CFRetained<CGImage>> {
    let data = bytes_of(it, store)?;
    if is_pdf(it) {
        let doc = pdf(&data)?;
        return shrink(&pdf_page_image(&doc, 0, max as f64)?, max);
    }
    shrink(&data, max)
}

fn out_file(name: &str) -> Option<PathBuf> {
    let dir = out_dir().join(format!("{:x}", crate::util::now()));
    std::fs::create_dir_all(&dir).ok()?;
    Some(dir.join(name))
}

fn base_name(it: &Item) -> String {
    match it.files.first() {
        Some(f) => {
            let n = file_name(f);
            n.rsplit_once('.').map_or(n, |x| x.0).to_string()
        }
        None if it.kind == Kind::Pdf => "Page".into(),
        None => "Image".into(),
    }
}

fn picture(png_or_jpeg: Vec<u8>, uti: &str) -> NewContent {
    NewContent { pixels: pixel_size(&png_or_jpeg), thumb: thumb(&png_or_jpeg), reps: vec![(uti.into(), png_or_jpeg)], ..Default::default() }
}

fn pdf_content(data: Vec<u8>) -> NewContent {
    let t = pdf(&data).and_then(|d| pdf_page_image(&d, 0, 128.0));
    NewContent { pages: pdf_pages(&data), thumb: t, reps: vec![(uti::PDF.into(), data)], ..Default::default() }
}

fn zip(items: &[Item]) -> Option<NewContent> {
    let files: Vec<&String> = items.iter().flat_map(|i| &i.files).collect();
    let name = if files.len() == 1 { format!("{}.zip", file_name(files[0])) } else { "Files.zip".into() };
    let out = out_file(&name)?;
    for f in files {
        let p = Path::new(f);
        let ok = std::process::Command::new("/usr/bin/zip")
            .current_dir(p.parent()?)
            .args(["-r", "-q", "-X"])
            .arg(&out)
            .arg(format!("./{}", p.file_name()?.to_str()?))
            .status()
            .is_ok_and(|s| s.success());
        if !ok {
            return None;
        }
    }
    Some(NewContent { files: vec![out.to_str()?.into()], ..Default::default() })
}

/// Does what the list asked for.
pub fn run(job: Job, store: &Store) -> Made {
    let fail = |m: &str| Made::Failed(m.into());
    let one = |c: Option<NewContent>, m: &str| c.map_or_else(|| fail(m), |c| Made::Things(vec![c]));
    match job {
        Job::FindText(items) => {
            let mut out = vec![];
            for it in &items {
                let Some(data) = bytes_of(it, store) else { return fail("The file is not there any more") };
                match if is_pdf(it) { read_pdf(&data) } else { read_picture(&data, false) } {
                    Ok(t) => out.push(t),
                    Err(e) => return Made::Failed(e),
                }
            }
            Made::Text(out.join("\n\n"))
        }
        Job::Pages { item, pages } => one(bytes_of(&item, store).and_then(|d| pick_pages(&d, &pages)).map(pdf_content), "Those pages could not be taken out"),
        Job::Make { action, items } => {
            if action.is_instant() {
                let texts: Vec<String> = if matches!(action, Action::FileNames | Action::FilePaths) {
                    texts_of(&items.iter().collect::<Vec<_>>(), action)
                } else {
                    items.iter().flat_map(|i| if i.kind == Kind::Group { i.members.iter().collect() } else { vec![i] }).map(|i| full_text(i, store)).collect()
                };
                let refs: Vec<&str> = texts.iter().map(String::as_str).collect();
                return Made::Text(run_text(action, &refs));
            }
            if action == Action::ZipFiles {
                return one(zip(&items), "The files could not be zipped");
            }
            let mut data = vec![];
            for it in &items {
                match bytes_of(it, store) {
                    Some(d) => data.push(d),
                    None => return fail("The file is not there any more"),
                }
            }
            let (it, first) = (&items[0], &data[0]);
            match action {
                Action::ReadText | Action::PdfText => run(Job::FindText(items), store),
                Action::ImageJpeg => one(to_jpeg(first).map(|d| picture(d, uti::JPEG)), "The JPEG could not be made"),
                Action::ImageHalf => one(
                    pixel_size(first).and_then(|(w, h)| shrink(first, (w.max(h) / 2).max(1))).and_then(|i| encode(&i, NSBitmapImageFileType::PNG, 1.0)).map(|d| picture(d, uti::PNG)),
                    "The picture could not be made smaller",
                ),
                Action::ImageFile => one(
                    (|| {
                        let png = if it.reps.first()?.uti == uti::PNG { first.clone() } else { to_png(first)? };
                        let p = out_file(&format!("{}.png", base_name(it)))?;
                        std::fs::write(&p, &png).ok()?;
                        Some(NewContent { files: vec![p.to_str()?.into()], pixels: pixel_size(&png), thumb: thumb(&png), ..Default::default() })
                    })(),
                    "The file could not be written",
                ),
                Action::ToPdf | Action::MergePdf => {
                    if !need("PDFKit") {
                        return fail("This Mac could not start its PDF tools");
                    }
                    let new = unsafe { PDFDocument::new() };
                    for (it, d) in items.iter().zip(&data) {
                        if add_to(&new, d, is_pdf(it)).is_none() {
                            return fail("One of them could not be read");
                        }
                    }
                    one(unsafe { new.dataRepresentation() }.map(|d| pdf_content(d.to_vec())), "The PDF could not be made")
                }
                Action::PdfImages => one(
                    (|| {
                        let doc = pdf(first)?;
                        let mut files = vec![];
                        for n in 0..unsafe { doc.pageCount() }.min(200) {
                            let p = out_file(&format!("{} {}.png", base_name(it), n + 1))?;
                            std::fs::write(&p, pdf_page_image(&doc, n, 2000.0)?).ok()?;
                            files.push(p.to_str()?.to_string());
                        }
                        Some(NewContent { files, ..Default::default() })
                    })(),
                    "The pages could not be made into images",
                ),
                _ => fail("That change isn't available"),
            }
        }
    }
}

/// Clears files made for earlier pastes.
pub fn clean_out_dir() {
    let _ = std::fs::remove_dir_all(out_dir());
}

pub fn has_tool_zip() -> bool {
    tool("/usr/bin/zip", &["-v"], None).is_some_and(|r| r.0 == 0)
}
