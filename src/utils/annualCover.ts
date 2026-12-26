import { shallowRef } from "vue";
import annualArtwork from "../assets/annualCover.jpeg";

const cache = new Map<number, string>();
const artwork = shallowRef<HTMLImageElement>();
let loading = false;

async function loadArtwork() {
  loading = true;
  const image = new Image();
  image.src = annualArtwork;
  await Promise.allSettled([
    image.decode(),
    document.fonts.load("800 107px Montserrat", "Мой"),
    document.fonts.load("900 240px Montserrat", "2026"),
  ]);
  artwork.value = image;
}

export function annualCoverHue(year: number): number {
  return (208 + (year - 2026) * 137.508) % 360;
}

export function annualCover(year: number): string | null {
  const image = artwork.value;
  if (!image) {
    if (!loading) void loadArtwork();
    return null;
  }
  const cached = cache.get(year);
  if (cached) return cached;

  const canvas = document.createElement("canvas");
  canvas.width = canvas.height = 1000;
  const ctx = canvas.getContext("2d");
  if (!ctx) return null;

  const hue = annualCoverHue(year);
  ctx.fillStyle = "#111114";
  ctx.fillRect(0, 0, 1000, 1000);
  if (image.naturalWidth) {
    // Keep the top corner of the cassette below the title as the crop changes.
    const phase = (year - 2026) * 2.4;
    const angle = -0.02 + 0.12 * Math.sin(phase - 0.8);
    const zoom = 1.23 + 0.03 * Math.cos(phase);
    ctx.save();
    ctx.translate(500 + 20 * Math.sin(phase), 370 + zoom * (286 * Math.cos(angle) + 150 * Math.sin(angle)));
    ctx.rotate(angle);
    ctx.scale(zoom, zoom);
    ctx.drawImage(image, -500, -500, 1000, 1000);
    // Mirror the background above the photo for the title.
    ctx.scale(1, -1);
    ctx.drawImage(image, -500, 499, 1000, 1000);
    ctx.restore();
    if (year !== 2026) {
      ctx.globalCompositeOperation = "color";
      ctx.fillStyle = `hsl(${hue}, 42%, 50%)`;
      ctx.fillRect(0, 0, 1000, 1000);
      ctx.globalCompositeOperation = "source-over";
    }
    // Lift the midtones without clipping the highlights on the cassette.
    ctx.save();
    ctx.globalCompositeOperation = "screen";
    ctx.globalAlpha = 0.32;
    ctx.drawImage(canvas, 0, 0);
    ctx.restore();
  }

  ctx.fillStyle = `hsl(${hue}, 55%, 84%)`;
  ctx.font = "800 107px Montserrat, sans-serif";
  ctx.letterSpacing = "-5px";
  ctx.fillText("Мой", 67, 144);
  ctx.fillStyle = "#fafafa";
  ctx.font = "900 240px Montserrat, sans-serif";
  ctx.letterSpacing = "-6px";
  ctx.fillText(String(year), 60, 337);

  const url = canvas.toDataURL("image/jpeg", 0.94);
  cache.set(year, url);
  return url;
}
