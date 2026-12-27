"use strict";

// Ask the actual encoder. Character counts alone cannot determine QR capacity.
async function directQR(body, files) {
  if (files.length > 1) return false;
  const file = files[0];
  if (file) {
    // Bound the read by the absolute QR character limit, including base64 expansion.
    if (4 * Math.ceil(file.size / 3) > 7089) return false;
    const data = btoa(
      String.fromCharCode(...new Uint8Array(await file.arrayBuffer())),
    );
    body =
      "data:application/octet-stream;name=" +
      encodeURIComponent(file.name) +
      ";base64," +
      data;
  }
  if (!body?.trim()) throw Error(da.choose);
  if (body.length > 7089) return false;
  let blob;
  try {
    blob = await api("qr", { body }, true);
  } catch (err) {
    if (err.status === 422) return false;
    throw err;
  }
  modal(
    "directQr",
    `<p>${file ? da.directFile : da.directText}</p><div class="qr direct"></div><p>${da.directWarning}</p>`,
  );
  displayQr(blob, $(".qr"));
  return true;
}
async function renderQR(body, target) {
  displayQr(await api("qr", { body }, true), target);
}
function displayQr(blob, target) {
  if (!target.isConnected) return;
  const url = URL.createObjectURL(blob);
  target.innerHTML = `<img alt="${da.qr}" src="${url}"><a href="${url}" download="PocketKit.svg">${da.download}</a>`;
  const observer = new MutationObserver(() => {
    if (!target.isConnected) {
      URL.revokeObjectURL(url);
      observer.disconnect();
    }
  });
  observer.observe(dialog, { childList: true });
}

function localShare(value) {
  try {
    const url = new URL(value, location.origin);
    if (
      url.origin === location.origin &&
      !url.username &&
      !url.password &&
      /^\/s\/[a-f0-9]{64}$/.test(url.pathname)
    )
      return url.pathname;
  } catch {}
  return null;
}
function scanned(value) {
  stopScan();
  const link = localShare(value.trim());
  if (link) {
    location.assign(link);
    return;
  }
  // Never navigate to an external URL or execute a data URI from a camera frame.
  const file = value.match(
    /^data:application\/octet-stream;name=([^;,]+);base64,([A-Za-z0-9+/=]*)$/,
  );
  if (file) {
    try {
      const name = decodeURIComponent(file[1]).replace(
        /[\\/\x00-\x1f\u202a-\u202e]/g,
        "_",
      );
      const bytes = Uint8Array.from(atob(file[2]), (c) => c.charCodeAt(0));
      modal(
        "directQr",
        `<div class="stack"><p>${esc(name)}</p>${button("qrFile", "receive", "download", "primary")}</div>`,
      );
      $("dialog [data-do=qrFile]").onclick = () =>
        saveBlob(new Blob([bytes], { type: "application/octet-stream" }), name);
      return;
    } catch {
      /* Treat malformed data as plain text. */
    }
  }
  modal("directQr", '<div id="qr-text"></div>');
  showText($("#qr-text"), value);
}

let scanner, decoder;
function loadDecoder() {
  if (!decoder)
    decoder = new Promise((resolve, reject) => {
      const script = document.createElement("script");
      script.src = "/static/jsqr.min.js";
      script.onload = () => resolve(window.jsQR);
      script.onerror = () => {
        decoder = null;
        reject(Error(da.network));
      };
      document.head.append(script);
    });
  return decoder;
}
function stopScan() {
  if (!scanner) return;
  clearTimeout(scanner.timer);
  scanner.stream?.getTracks().forEach((track) => track.stop());
  scanner.video.srcObject = null;
  scanner = null;
}
window.addEventListener("pagehide", stopScan);
document.addEventListener("visibilitychange", () => {
  if (document.hidden && scanner) {
    stopScan();
    $("#scan-status").textContent = da.cameraStopped;
  }
});
function decodeFrame(decode, source, width, height) {
  const canvas = document.createElement("canvas");
  const scale = Math.min(1, 1100 / Math.max(width, height));
  canvas.width = Math.round(width * scale);
  canvas.height = Math.round(height * scale);
  if (!canvas.width || !canvas.height) return;
  const ctx = canvas.getContext("2d", { willReadFrequently: true });
  ctx.drawImage(source, 0, 0, canvas.width, canvas.height);
  const data = ctx.getImageData(0, 0, canvas.width, canvas.height);
  return decode(data.data, data.width, data.height)?.data;
}
async function scan() {
  modal(
    "scan",
    `<div class="stack">
   <video id="scanner" playsinline muted hidden></video>
   <p role="status" id="scan-status">${da.scanHint}</p>
   <label class="qr-file">${icon("photo")}${da.scanImage}<input type="file" accept="image/*"></label>
   </div>`,
  );
  const video = $("#scanner"),
    status = $("#scan-status");
  const current = { video };
  scanner = current;
  $(".qr-file input").onchange = async (e) => {
    const file = e.target.files[0];
    if (!file) return;
    stopScan();
    video.hidden = true;
    const url = URL.createObjectURL(file);
    try {
      status.textContent = da.loading;
      const image = new Image();
      image.src = url;
      await image.decode();
      const value = decodeFrame(
        await loadDecoder(),
        image,
        image.naturalWidth,
        image.naturalHeight,
      );
      if (!status.isConnected) return;
      if (value) scanned(value);
      else status.textContent = da.noQr;
    } catch {
      status.textContent = da.noQr;
    } finally {
      URL.revokeObjectURL(url);
      e.target.value = "";
    }
  };
  try {
    const decode = await loadDecoder();
    if (scanner !== current) return;
    const stream = await navigator.mediaDevices.getUserMedia({
      video: { facingMode: { ideal: "environment" }, width: { ideal: 1280 } },
      audio: false,
    });
    if (scanner !== current) {
      stream.getTracks().forEach((t) => t.stop());
      return;
    }
    current.stream = stream;
    video.srcObject = stream;
    video.hidden = false;
    await video.play();
    const read = () => {
      if (scanner !== current) return;
      try {
        const value = decodeFrame(
          decode,
          video,
          video.videoWidth,
          video.videoHeight,
        );
        if (value) {
          scanned(value);
          return;
        }
      } catch {
        /* The camera may not have supplied a frame yet. */
      }
      current.timer = setTimeout(read, 250);
    };
    read();
  } catch {
    if (scanner === current) {
      stopScan();
      video.hidden = true;
      status.textContent = da.noCamera;
    }
  }
}
