from PIL import Image, ImageDraw, ImageFont

def make_icon(size=256, filename="icon.ico"):
    img = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    draw = ImageDraw.Draw(img)
    bg = (22, 25, 32, 255)
    accent = (224, 72, 46, 255)
    pad = size // 12
    draw.rounded_rectangle([(pad, pad), (size - pad, size - pad)], radius=size // 6, fill=bg)
    draw.rounded_rectangle([(pad, pad), (size - pad, size - pad)], radius=size // 6, outline=accent, width=size // 20)
    text = "R"
    try:
        font = ImageFont.truetype("arialbd.ttf", size // 2)
    except Exception:
        font = ImageFont.load_default()
    bbox = draw.textbbox((0, 0), text, font=font)
    tw = bbox[2] - bbox[0]
    th = bbox[3] - bbox[1]
    draw.text(((size - tw) / 2 - bbox[0], (size - th) / 2 - bbox[1]), text, fill=accent, font=font)
    sizes = [(16, 16), (32, 32), (48, 48), (64, 64), (128, 128), (256, 256)]
    img.save(filename, format="ICO", sizes=sizes)
    print(f"✅ Готово: {filename}")

if __name__ == "__main__":
    make_icon()