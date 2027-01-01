// A screenshot of a virtual screen: `xwd` of its root window, turned into a
// PNG here (no image tools are installed). GPUI Kit's own screenshot isn't
// implemented on Linux.
import { execFileSync } from "node:child_process";
import { writeFileSync } from "node:fs";
import { deflateSync } from "node:zlib";

const CRC = new Int32Array(256).map((_, n) => {
  let c = n;
  for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
  return c;
});
const crc32 = (bytes) => {
  let c = -1;
  for (const byte of bytes) c = CRC[(c ^ byte) & 0xff] ^ (c >>> 8);
  return (c ^ -1) >>> 0;
};
const chunk = (type, data) => {
  const out = Buffer.alloc(12 + data.length);
  out.writeUInt32BE(data.length, 0);
  out.write(type, 4, "latin1");
  data.copy(out, 8);
  out.writeUInt32BE(crc32(out.subarray(4, 8 + data.length)), 8 + data.length);
  return out;
};

/** A PNG of a ZPixmap XWD dump of 24 or 32 bits a pixel; `crop` keeps only its top left `{ width, height }`. */
export function xwdToPng(xwd, crop) {
  const field = (at) => xwd.readUInt32BE(at * 4);
  const headerSize = field(0);
  const width = Math.min(field(4), crop?.width ?? Infinity);
  const height = Math.min(field(5), crop?.height ?? Infinity);
  const byteOrder = field(7);
  const bitsPerPixel = field(11);
  const bytesPerLine = field(12);
  const ncolors = field(19);
  if (bitsPerPixel !== 32 && bitsPerPixel !== 24) throw new Error(`xwd: ${bitsPerPixel} bits a pixel isn't read here`);
  const size = bitsPerPixel / 8;
  const data = headerSize + ncolors * 12;
  const raw = Buffer.alloc((width * 3 + 1) * height);
  for (let y = 0; y < height; y++) {
    raw[y * (width * 3 + 1)] = 0;
    for (let x = 0; x < width; x++) {
      const at = data + y * bytesPerLine + x * size;
      const [r, g, b] = byteOrder === 0 ? [xwd[at + 2], xwd[at + 1], xwd[at]] : [xwd[at + size - 3], xwd[at + size - 2], xwd[at + size - 1]];
      const to = y * (width * 3 + 1) + 1 + x * 3;
      raw[to] = r;
      raw[to + 1] = g;
      raw[to + 2] = b;
    }
  }
  const head = Buffer.alloc(13);
  head.writeUInt32BE(width, 0);
  head.writeUInt32BE(height, 4);
  head[8] = 8;
  head[9] = 2;
  return Buffer.concat([Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]), chunk("IHDR", head), chunk("IDAT", deflateSync(raw)), chunk("IEND", Buffer.alloc(0))]);
}

/** Writes a PNG of virtual screen `display` to `path`: all of it, or its top left `crop` ({ width, height }). */
export function screenshotDisplay(display, path, crop) {
  const xwd = execFileSync("xwd", ["-root", "-silent", "-display", display], { maxBuffer: 64 * 1024 * 1024 });
  writeFileSync(path, xwdToPng(xwd, crop));
}
