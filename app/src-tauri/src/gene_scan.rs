//! Скан генов по скриншоту: снимок экрана (GDI) -> встроенный OCR Windows
//! -> разбор последовательностей G/Y/H/X/W для калькулятора генетики.

use windows::Globalization::Language;
use windows::Graphics::Imaging::BitmapDecoder;
use windows::core::HSTRING;
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::{DataWriter, InMemoryRandomAccessStream};
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, GetDIBits,
    ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, SRCCOPY,
};
use windows::Win32::UI::WindowsAndMessaging::{GetDesktopWindow, GetWindowRect};

/// Снимок всего экрана: BGRA-буфер, ширина, высота.
fn capture_screen() -> anyhow::Result<(Vec<u8>, i32, i32)> {
    unsafe {
        let hwnd = GetDesktopWindow();
        let mut rc = RECT::default();
        GetWindowRect(hwnd, &mut rc).map_err(|e| anyhow::anyhow!("GetWindowRect: {e}"))?;
        let w = rc.right - rc.left;
        let h = rc.bottom - rc.top;
        if w <= 0 || h <= 0 {
            anyhow::bail!("пустой экран");
        }
        let hdc_screen = GetDC(None);
        let hdc_mem = CreateCompatibleDC(Some(hdc_screen));
        let hbmp = CreateCompatibleBitmap(hdc_screen, w, h);
        let old = SelectObject(hdc_mem, hbmp.into());
        BitBlt(hdc_mem, 0, 0, w, h, Some(hdc_screen), 0, 0, SRCCOPY)
            .map_err(|e| anyhow::anyhow!("BitBlt: {e}"))?;

        let mut bi = BITMAPINFO::default();
        bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        bi.bmiHeader.biWidth = w;
        bi.bmiHeader.biHeight = -h; // top-down
        bi.bmiHeader.biPlanes = 1;
        bi.bmiHeader.biBitCount = 32;
        bi.bmiHeader.biCompression = BI_RGB.0;

        let mut buf = vec![0u8; (w as usize) * (h as usize) * 4];
        let copied = GetDIBits(
            hdc_mem,
            hbmp,
            0,
            h as u32,
            Some(buf.as_mut_ptr() as *mut _),
            &mut bi,
            DIB_RGB_COLORS,
        );
        SelectObject(hdc_mem, old);
        let _ = DeleteObject(hbmp.into());
        let _ = DeleteDC(hdc_mem);
        ReleaseDC(None, hdc_screen);
        if copied == 0 {
            anyhow::bail!("GetDIBits не смог снять экран");
        }
        Ok((buf, w, h))
    }
}

/// Собрать BMP-файл из BGRA-буфера (строки переворачиваем: BMP — bottom-up).
fn build_bmp(pixels: &[u8], w: i32, h: i32) -> Vec<u8> {
    let (w, h) = (w as usize, h as usize);
    let row = w * 4;
    let pixel_bytes = row * h;
    let file_size = 54 + pixel_bytes;
    let mut out = Vec::with_capacity(file_size);
    // BITMAPFILEHEADER
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&(file_size as u32).to_le_bytes());
    out.extend_from_slice(&[0u8; 4]);
    out.extend_from_slice(&54u32.to_le_bytes());
    // BITMAPINFOHEADER
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(w as i32).to_le_bytes());
    out.extend_from_slice(&(h as i32).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
    out.extend_from_slice(&(pixel_bytes as u32).to_le_bytes());
    out.extend_from_slice(&[0, 0, 0, 0]); // ppm x
    out.extend_from_slice(&[0, 0, 0, 0]); // ppm y
    out.extend_from_slice(&0u32.to_le_bytes()); // colors
    out.extend_from_slice(&0u32.to_le_bytes()); // important
    // Пиксели снизу вверх.
    for y in (0..h).rev() {
        out.extend_from_slice(&pixels[y * row..(y + 1) * row]);
    }
    out
}

/// Распознать текст на снимке встроенным OCR Windows.
fn ocr_screen() -> anyhow::Result<String> {
    let (pixels, w, h) = capture_screen()?;
    let bmp = build_bmp(&pixels, w, h);

    let stream = InMemoryRandomAccessStream::new()?;
    let writer = DataWriter::CreateDataWriter(&stream)?;
    writer.WriteBytes(&bmp)?;
    writer.StoreAsync()?.join()?;
    writer.FlushAsync()?.join()?;
    // Перематываем поток на начало.
    let seeker = stream.clone();
    seeker.Seek(0)?;

    let decoder = BitmapDecoder::CreateAsync(&stream)?.join()?;
    let bitmap = decoder.GetSoftwareBitmapAsync()?.join()?;

    let engine = OcrEngine::TryCreateFromUserProfileLanguages().ok().or_else(|| {
        let lang = Language::CreateLanguage(&HSTRING::from("en-US")).ok()?;
        OcrEngine::TryCreateFromLanguage(&lang).ok()
    });
    let Some(engine) = engine else {
        anyhow::bail!("OCR недоступен в системе — установите языковой пакет Windows");
    };
    let result = engine.RecognizeAsync(&bitmap)?.join()?;
    Ok(result.Text()?.to_string())
}

/// Разбор последовательностей генов из распознанного текста.
pub fn parse_genes(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for raw in text.split_whitespace() {
        let t: String = raw
            .chars()
            .filter(|c| c.is_ascii_alphabetic())
            .collect::<String>()
            .to_uppercase();
        if t.len() >= 4 && t.len() <= 6 && t.chars().all(|c| "GYHXW".contains(c)) {
            if !out.contains(&t) {
                out.push(t);
            }
        }
    }
    out
}

/// Полный скан: снимок экрана -> список последовательностей генов.
pub fn scan_genes() -> Result<Vec<String>, String> {
    let text = ocr_screen().map_err(|e| e.to_string())?;
    let genes = parse_genes(&text);
    if genes.is_empty() {
        return Err("На скриншоте не найдено последовательностей генов (G/Y/H/X/W). Сделайте скриншот с открытыми генами семян.".into());
    }
    Ok(genes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_gene_words_only() {
        let text = "Seed GGYGYH YHHY XGGYYY 1234 storage WWWW";
        assert_eq!(parse_genes(text), vec!["GGYGYH", "YHHY", "XGGYYY", "WWWW"]);
    }
}
