// G.711, which cameras like and browsers need not know: one byte for each sample. Plain tables, no page.

function mu(byte) {
  const given = ~byte & 0xff;
  const size = ((((given & 0x0f) << 3) + 0x84) << ((given >> 4) & 7)) - 0x84;
  return (given & 0x80 ? -size : size) / 32768;
}

function a(byte) {
  const given = byte ^ 0x55;
  const part = (given >> 4) & 7;
  const low = ((given & 0x0f) << 4) + 8;
  const size = part ? (low + 0x100) << (part - 1) : low;
  return (given & 0x80 ? size : -size) / 32768;
}

const table = (of) => Float32Array.from({ length: 256 }, (_, byte) => of(byte));

/** What each byte is as a sample from -1 to 1, by the name of the codec. */
export const G711 = { ulaw: table(mu), alaw: table(a) };
