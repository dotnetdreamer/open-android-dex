/**
 * Whether this webview decodes H.264 with WebCodecs: the phone's Linux desktop
 * comes over adb as that and nothing else. Many computers with Linux have no
 * such decoder. There the desktop is shown by the phone's own page, which
 * comes through remote access only.
 */
export async function canDecode(): Promise<boolean> {
  if (typeof VideoDecoder === "undefined" || typeof EncodedVideoChunk === "undefined") return false;
  try {
    const r = await VideoDecoder.isConfigSupported({ codec: "avc1.640033", optimizeForLatency: true });
    return r.supported === true;
  } catch {
    return false;
  }
}
