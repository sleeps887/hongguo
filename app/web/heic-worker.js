importScripts("vendor/libheif-bundle.js");

let decoder = null;

function ensureDecoder() {
  if (!decoder) {
    const mod = self.libheif();
    decoder = new mod.HeifDecoder();
  }
  return decoder;
}

self.onmessage = (e) => {
  const { id, buffer } = e.data || {};
  try {
    const dec = ensureDecoder();
    const u8 = new Uint8Array(buffer);
    const imgs = dec.decode(u8);
    if (!imgs || !imgs.length) {
      self.postMessage({ id, error: "empty heif" });
      return;
    }
    const img = imgs[0];
    const width = img.get_width();
    const height = img.get_height();
    const data = new Uint8ClampedArray(width * height * 4);
    img.display({ data, width, height }, (res) => {
      if (!res) {
        self.postMessage({ id, error: "display failed" });
        return;
      }
      self.postMessage({ id, width, height, rgba: data.buffer }, [data.buffer]);
    });
  } catch (err) {
    self.postMessage({ id, error: String(err) });
  }
};
